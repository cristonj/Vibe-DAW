import { initializeApp } from 'firebase/app';
import {
  browserSessionPersistence, getAuth, GoogleAuthProvider, indexedDBLocalPersistence, OAuthProvider,
  setPersistence, signInWithPopup, signOut,
} from 'firebase/auth';
import { initializeAppCheck, ReCaptchaEnterpriseProvider } from 'firebase/app-check';
import { doc, getDoc, getFirestore, serverTimestamp, setDoc, setLogLevel } from 'firebase/firestore/lite';
import { parseLink, exchange, execute } from './channel.mjs';
import { persistenceFor, rememberDevice, forgetDevice, readDevice, resumeLink } from './pairing.mjs';
import { projectStore } from './store.mjs';
import { cloudAccount, deleteAccount } from './account.mjs';
import * as browser from './legacy.mjs';

setLogLevel('silent');
const version = '2026-10-20';
let link = parseLink(location.hash);
const resuming = location.hash === '#resume' || (!location.hash && history.state?.paired === true);
history.replaceState(resuming ? { paired: true } : null, '', location.pathname);
const el = id => document.getElementById(id);
function screen(title, text) {
  el('title').textContent = title;
  el('status').textContent = text;
}
const warn = text => { el('warning').textContent = text; };
let app, auth, controller;
function busy(value) {
  for (const button of document.querySelectorAll('form button')) button.disabled = value;
}
function message(error) {
  switch (error?.code) {
    case 'auth/popup-closed-by-user': return 'Sign-in canceled. Choose an account to try again.';
    case 'auth/popup-blocked': return 'Allow sign-in popups for vibedaw.org, then try again.';
    case 'auth/operation-not-allowed': return 'This sign-in method is unavailable. Try another linked account.';
    case 'permission-denied':
    case 'storage/unauthorized': return 'Vibe could not verify access. Check your account and reconnect.';
    case 'auth/user-mismatch': return 'That is a different account. Choose the one you want to delete.';
    case 'auth/network-request-failed':
    case 'unavailable': return 'Check your connection, then try again. Your local songs are safe.';
    default: return error instanceof Error && !error.code && error.name === 'Error'
      ? error.message.slice(0, 240) : 'Could not complete this request. Reconnect Vibe and try again.';
  }
}
function signedIn(value) {
  el('logout').hidden = el('leave').hidden = !value;
  if (!value) el('deletion').hidden = true;
}
function finished(text, title = 'Disconnected') {
  controller?.abort();
  controller = undefined;
  el('stop').hidden = el('pair').hidden = true;
  signedIn(Boolean(auth?.currentUser));
  el('home').hidden = false;
  screen(title, text);
}

async function forget() {
  history.replaceState(null, '', location.pathname);
  await forgetDevice().catch(() => warn('Clear site data to remove the browser pairing.'));
}

async function session(user, saved) {
  const uid = user?.uid ?? null;
  const store = user ? projectStore(app, uid) : null;
  const account = user?.email || user?.displayName || (user ? 'Vibe account' : 'This browser');
  const remember = !saved && Boolean(uid && el('remember').checked);
  controller = new AbortController();
  const signal = controller.signal;
  const send = body => exchange(link, body, signal);
  let delay = 750;
  while (!signal.aborted) {
    if (uid && auth.currentUser?.uid !== uid) {
      await forget();
      finished('Your account changed. Pair this browser again in Projects.');
      return;
    }
    if (!link && saved) {
      el('stop').hidden = false;
      signedIn(true);
      screen('Waiting for Vibe', 'Open the desktop app to resume. This tab can stay in the background. Disconnect to forget this computer.');
      try {
        link = await resumeLink(saved, uid, version, AbortSignal.any([signal, AbortSignal.timeout(7000)]));
        if (signal.aborted) return;
        if (auth.currentUser?.uid !== uid) continue;
      } catch {
        if (signal.aborted) return;
        await new Promise(resolve => setTimeout(resolve, delay));
        delay = Math.min(delay * 2, 12000);
        continue;
      }
    }
    try {
      const hello = await send({ type: 'hello', account, uid: uid ?? 'local-browser', localOnly: !user, remember: remember && !saved });
      if (hello.type !== 'ready') throw new Error('No connection');
      if (remember && !saved) {
        try {
          saved = await rememberDevice(link, uid, version, hello.pairKey);
          history.replaceState({ paired: true }, '', location.pathname);
        } catch {
          // If IndexedDB couldn't retain its key, keep this session usable
          // without leaving the app waiting for an unavailable device.
          if (hello.pairKey) await send({ type: 'forget' }).catch(() => {});
          warn('This connection works for now. To remember it, update Vibe and allow storage for this site.');
        }
      }
      delay = 750;
      el('pair').hidden = true;
      el('stop').hidden = false;
      signedIn(Boolean(user));
      screen('Return to Vibe', saved
        ? 'This computer is paired. Keep this tab open for automatic sync. Disconnect to forget it.'
        : 'Keep this tab open while you use Projects. Disconnect when you finish syncing.');
      for (;;) {
        const command = await send({ type: 'poll' });
        if (uid && auth.currentUser?.uid !== uid) break;
        if (command.type === 'wait') continue;
        let response;
        try {
          if (command.type === 'signout') await signOut(auth);
          if (['disconnect', 'signout'].includes(command.type)) break;
          const result = await execute(command, store, browser, uid);
          if (uid && auth.currentUser?.uid !== uid) break;
          response = { type: 'result', ...result };
        } catch (error) {
          response = { type: 'error', message: message(error) };
        }
        await send(response);
      }
      if (saved) await forget();
      await send({ type: 'bye' }).catch(() => {});
      finished('Your project connection is closed. You can close this tab.');
      return;
    } catch {
      if (signal.aborted) return;
      if (!saved) {
        finished('Reconnect from File → Projects. If prompted, allow this page to connect to the app on this computer.');
        return;
      }
      link = null;
    }
  }
}

async function connect(provider) {
  if (!link) return;
  warn('');
  if (provider && !el('agree').checked) {
    warn('Review the cloud terms and check the box before continuing.');
    el('agree').focus();
    return;
  }
  busy(true);
  try {
    let user;
    if (provider) {
      // This also moves a session that is already signed in.
      await setPersistence(auth, persistenceFor(el('remember').checked,
        { local: indexedDBLocalPersistence, session: browserSessionPersistence }));
      user = provider === 'resume' ? auth.currentUser : (await signInWithPopup(auth,
        provider === 'apple' ? new OAuthProvider('apple.com') : new GoogleAuthProvider())).user;
      if (!user) throw new Error('Choose an account to continue.');
      const db = getFirestore(app);
      const receipt = doc(db, 'users', user.uid, 'legal', 'current');
      const prior = (await getDoc(receipt)).data();
      if (!prior?.adult || prior.termsVersion !== version || prior.privacyVersion !== version) {
        await setDoc(receipt, { termsVersion: version, privacyVersion: version, adult: true, acceptedAt: serverTimestamp() });
      }
      if (auth.currentUser?.uid !== user.uid) throw new Error('Your account changed. Reconnect from Vibe.');
    }
    await session(user);
  } catch (error) {
    warn(message(error));
  } finally {
    busy(false);
  }
}
async function end(logout) {
  if (logout && auth) {
    try { await signOut(auth); } catch { warn('Could not sign out. Check your connection and try again.'); return; }
  }
  // Stop responding immediately, even if a cloud request is still finishing.
  controller?.abort();
  if (logout || history.state?.paired) await forget();
  if (link) exchange(link, { type: 'bye' }, AbortSignal.timeout(18000)).catch(() => {});
  finished(logout ? 'Signed out of Vibe. You can close this tab.' : 'You can close this tab. Any save in progress may still finish.');
}
el('stop').onclick = () => end(false);
el('logout').onclick = () => end(true);

el('leave').onclick = () => {
  el('deletion-account').textContent = auth.currentUser?.email || auth.currentUser?.displayName || 'your account';
  el('deletion-word').value = '';
  el('deletion-go').disabled = true;
  el('leave').hidden = true;
  el('deletion').hidden = false;
  el('deletion-word').focus();
};
el('deletion-word').oninput = e => {
  el('deletion-go').disabled = e.target.value.trim().toLowerCase() !== 'delete';
};
el('deletion-cancel').onclick = () => {
  el('deletion').hidden = true;
  el('leave').hidden = false;
  el('leave').focus();
};
el('deletion-go').onclick = async () => {
  warn('');
  const buttons = [el('deletion-go'), el('deletion-cancel'), el('deletion-word')];
  for (const each of buttons) each.disabled = true;
  try {
    // Nothing leaves the page until the sign-in succeeds, so the popup must open first.
    const io = cloudAccount(app, auth);
    await deleteAccount({
      ...io,
      async mark() {
        // Stop a song that is syncing right now from being refused halfway.
        controller?.abort();
        if (link) exchange(link, { type: 'bye' }, AbortSignal.timeout(18000)).catch(() => {});
        await io.mark();
      },
    }, text => screen('Deleting your account', text));
    await forget();
    finished('Your account and everything saved to it are gone. Songs on your computers are still there.', 'Account deleted');
  } catch (error) {
    screen('Your account is still here', 'Nothing more will be deleted until you try again.');
    warn(message(error));
    for (const each of buttons) each.disabled = false;
  }
};
window.addEventListener('pagehide', () => {
  if (!link || !history.state?.paired || !controller || controller.signal.aborted) return;
  controller.abort();
  exchange(link, { type: 'sleep' }, AbortSignal.timeout(18000)).catch(() => {});
});
window.addEventListener('pageshow', e => {
  if (e.persisted && history.state?.paired) location.reload();
});

async function start() {
  if (!link && !resuming) {
    el('home').hidden = false;
  } else if (link) {
    screen('Connect Vibe', 'Only continue if you opened Projects on this computer and the code in Vibe matches.');
    el('code').textContent = link.code;
    el('pair').hidden = false;
    el('local').onclick = () => connect(null);
  } else {
    screen('Resuming Vibe', 'Checking this browser profile…');
  }
  try {
    const config = await (await fetch('config.json', { cache: 'no-store', redirect: 'error' })).json();
    const { siteKey, ...options } = config;
    if (options.projectId !== 'vibe-daw' || !options.apiKey || !options.appId || !options.storageBucket || !options.authDomain) throw new Error();
    app = initializeApp(options);
    if (siteKey) initializeAppCheck(app, { provider: new ReCaptchaEnterpriseProvider(siteKey), isTokenAutoRefreshEnabled: true });
    auth = getAuth(app);
    await auth.authStateReady();
    if (controller) return;
    if (!link && !resuming) {
      signedIn(Boolean(auth.currentUser));
      return;
    }
    if (resuming) {
      const saved = await readDevice();
      if (!auth.currentUser || saved?.uid !== auth.currentUser.uid || saved.version !== version) {
        finished('Use the original browser profile, or choose Forget browser in Projects and sign in again.');
        return;
      }
      await session(auth.currentUser, saved);
      return;
    }
    if (auth.currentUser) {
      el('resume').hidden = false;
      el('resume').textContent = 'Continue as ' + (auth.currentUser.email || auth.currentUser.displayName || 'Vibe user');
      el('google').classList.remove('primary');
      signedIn(true);
    }
    el('cloud').hidden = false;
    for (const id of ['resume', 'google', 'apple']) el(id).onclick = () => connect(id);
  } catch {
    if (link && !controller) warn('Cloud sign-in is unavailable. You can still recover projects saved in this browser.');
  }
}
start();
