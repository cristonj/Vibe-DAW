import { exchange } from './channel.mjs';

// Structured cloning keeps a non-exportable Web Crypto key in this browser
// profile. Neither Firebase credentials nor the short-lived URL are stored.
function deviceStore(action) {
  return new Promise((resolve, reject) => {
    const open = indexedDB.open('vibe-desktop-pairing', 1);
    open.onupgradeneeded = () => open.result.createObjectStore('browser');
    open.onerror = () => reject(open.error);
    open.onsuccess = () => {
      const db = open.result;
      try {
        const tx = db.transaction('browser', 'readwrite');
        const request = action(tx.objectStore('browser'));
        tx.oncomplete = () => resolve(request.result);
        tx.onabort = () => reject(tx.error);
      } catch (error) {
        reject(error);
      } finally {
        db.close();
      }
    };
  });
}
const encode = bytes => btoa(String.fromCharCode(...new Uint8Array(bytes)));
function decode(value) {
  if (typeof value !== 'string' || !/^[A-Za-z0-9+/]{43}=$/.test(value)) throw new Error('Invalid pairing');
  return Uint8Array.from(atob(value), c => c.charCodeAt(0));
}

// Without "Remember this computer", the sign-in ends when the tab closes.
export const persistenceFor = (remember, { local, session }) => remember ? local : session;

export const readDevice = () => deviceStore(store => store.get('device'));
export const forgetDevice = () => deviceStore(store => store.delete('device'));

export async function rememberDevice(link, uid, version, secret) {
  const key = await crypto.subtle.importKey('raw', decode(secret),
    { name: 'HMAC', hash: 'SHA-256' }, false, ['sign', 'verify']);
  const port = Number(new URL(link.endpoint).port);
  const device = { key, uid, version, port };
  await deviceStore(store => store.put(device, 'device'));
  return device;
}

// Authentication runs before the first hello. Never trust the current holder
// of a localhost port on the strength of its address or an incoming URL.
export async function resumeLink(device, uid, version, signal) {
  if (!device || !uid || device.uid !== uid || device.version !== version) throw new Error('Check account');
  const { port, key } = device;
  if (!Number.isInteger(port) || port < 1024 || port > 65535) throw new Error('Unexpected port');
  const endpoint = 'http://127.0.0.1:' + port + '/exchange';
  const nonce = encode(crypto.getRandomValues(new Uint8Array(32)));
  const data = (role, peer) => new TextEncoder().encode(['vibe-pair-v1', role, port, nonce, peer].join('|'));
  const tag = async (role, peer) => encode(await crypto.subtle.sign('HMAC', key, data(role, peer)));
  const reply = await exchange({ endpoint, token: 'VibeResume1' },
    { nonce, proof: await tag('browser', '') }, signal);
  decode(reply.nonce);
  if (reply.type !== 'resume' ||
      !(await crypto.subtle.verify('HMAC', key, decode(reply.proof), data('desktop', reply.nonce)))) {
    throw new Error('Unknown desktop');
  }
  return { endpoint, token: await tag('session', reply.nonce) };
}
