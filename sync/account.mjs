import {
  deleteUser, GoogleAuthProvider, OAuthProvider, reauthenticateWithPopup, revokeAccessToken,
} from 'firebase/auth'
import {
  collection, doc, getDoc, getDocs, getFirestore, limit, query, serverTimestamp, setDoc, writeBatch,
} from 'firebase/firestore/lite'
import { deleteObject, getStorage, listAll, ref } from 'firebase/storage'

// Everything the cloud rules let an account store, including the former web studio's data.
export const COLLECTIONS = ['projects', 'samples', 'library']
export const DOCUMENTS = ['prefs/main', 'legal/current']
const PAGE = 400

/** Deletes an account in the only order that can't leave data behind.
 *
 * The person signs in again before anything changes. The marker comes next: from then
 * on the rules refuse every write to the account, so a computer that is still syncing
 * can't bring a song back. The sign-in goes last, because removing the rest needs it.
 * Running it again after a failure continues where it stopped. */
export async function deleteAccount(io, step = () => {}) {
  step('Confirm it’s you in the sign-in window.')
  await io.confirm()
  step('Deleting your songs and audio…')
  await io.mark()
  await io.audio()
  for (const name of COLLECTIONS) while (await io.page(name) > 0);
  await io.documents()
  step('Removing your sign-in…')
  await io.user()
}

export function cloudAccount(app, auth) {
  const user = auth.currentUser
  if (!user) throw new Error('Sign in before deleting your account.')
  const db = getFirestore(app)
  const own = (...path) => [db, 'users', user.uid, ...path]
  return {
    async confirm() {
      const apple = user.providerData.some(p => p.providerId === 'apple.com')
      const result = await reauthenticateWithPopup(user, apple ? new OAuthProvider('apple.com') : new GoogleAuthProvider())
      if (!apple) return
      // Apple keeps listing Vibe under a person's Apple ID until this is revoked.
      const token = OAuthProvider.credentialFromResult(result)?.accessToken
      if (!token) throw new Error('Apple did not confirm the sign-in. Nothing was deleted. Try again.')
      await revokeAccessToken(auth, token)
    },
    async mark() {
      const marker = doc(db, 'account_deletions', user.uid)
      if (!(await getDoc(marker)).exists()) await setDoc(marker, { requestedAt: serverTimestamp() })
    },
    async audio() {
      const { items } = await listAll(ref(getStorage(app), `users/${user.uid}/samples`))
      for (let i = 0; i < items.length; i += 8) {
        await Promise.all(items.slice(i, i + 8).map(item => deleteObject(item).catch(error => {
          if (error.code !== 'storage/object-not-found') throw error
        })))
      }
    },
    async page(name) {
      const found = await getDocs(query(collection(...own(name)), limit(PAGE)))
      if (found.empty) return 0
      const batch = writeBatch(db)
      for (const each of found.docs) batch.delete(each.ref)
      await batch.commit()
      return found.size
    },
    async documents() {
      const batch = writeBatch(db)
      for (const path of DOCUMENTS) batch.delete(doc(...own(...path.split('/'))))
      batch.delete(doc(...own()))
      await batch.commit()
    },
    user: () => deleteUser(user),
  }
}
