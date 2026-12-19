import { getAuth } from 'firebase/auth'
import {
  collection, doc, getDoc, getDocs, getFirestore, limit, orderBy,
  query, runTransaction, startAfter,
} from 'firebase/firestore/lite'
import { getBytes, getMetadata, getStorage, ref, uploadBytes } from 'firebase/storage'
import { createStore, validId } from './format.mjs'

export function projectStore(app, uid) {
  if (!validId(uid)) throw new Error('Invalid account.')
  const auth = getAuth(app)
  const db = getFirestore(app)
  const projects = collection(db, 'users', uid, 'projects')
  const audio = ref(getStorage(app), `users/${uid}/samples`)
  function checkAccount() {
    if (auth.currentUser?.uid !== uid) throw new Error('Account changed. Please reconnect.')
  }

  // Firestore Lite uses server reads. Never reconcile against an offline cache.
  return createStore({
    checkAccount,
    async *entries() {
      // Each document can contain almost a megabyte of project data.
      let cursor
      for (;;) {
        checkAccount()
        const page = await getDocs(query(projects, orderBy('updatedAt', 'desc'),
          ...(cursor ? [startAfter(cursor)] : []), limit(20)))
        for (const snapshot of page.docs) yield [snapshot.id, snapshot.data()]
        if (page.size < 20) break
        cursor = page.docs.at(-1)
      }
    },
    async get(id) {
      return (await getDoc(doc(projects, id))).data()
    },
    async commit(id, check, record) {
      const target = doc(projects, id)
      await runTransaction(db, async transaction => {
        checkAccount()
        await check((await transaction.get(target)).data())
        checkAccount()
        transaction.set(target, record)
      })
    },
    async download(key, maxBytes) {
      checkAccount()
      const bytes = new Uint8Array(await getBytes(ref(audio, key), maxBytes + 1))
      if (bytes.length > maxBytes) throw new Error('Cloud audio exceeds the sample size limit.')
      return bytes
    },
    async upload(key, bytes) {
      checkAccount()
      const target = ref(audio, key)
      try {
        const meta = await getMetadata(target)
        if (meta.size !== bytes.length) throw new Error('Stored audio has the wrong size.')
      } catch (error) {
        if (error.code !== 'storage/object-not-found') throw error
        checkAccount()
        // Concurrent uploads to a digest key always contain identical bytes.
        await uploadBytes(target, bytes, { contentType: 'audio/x-vibe-chunk' })
      }
    },
  })
}
