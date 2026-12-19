import { importWeb, validId } from './format.mjs'

// The web app used idb-keyval's default store. Only inspect it on explicit request,
// in this browser profile, without initializing a new database or changing its version.
const DATABASE = 'keyval-store'
const STORE = 'keyval'

async function existingDatabase() {
  const factory = globalThis.indexedDB
  if (!factory) throw new Error('Browser storage is unavailable.')
  if (factory.databases && !(await factory.databases()).some(db => db.name === DATABASE)) {
    return null
  }
  return new Promise((resolve, reject) => {
    const request = factory.open(DATABASE)
    // Also handles older browsers and deletion between databases() and open().
    request.onupgradeneeded = () => {
      request.transaction.abort()
      resolve(null)
    }
    request.onerror = () => reject(request.error)
    request.onsuccess = () => resolve(request.result)
  })
}

async function withProjects(uid, action) {
  if (uid !== null && !validId(uid)) throw new Error('Invalid account.')
  const db = await existingDatabase()
  if (!db) return null
  try {
    if (!db.objectStoreNames.contains(STORE)) return null
    // Check the account, revision and selected samples in one consistent snapshot.
    const store = db.transaction(STORE, 'readonly').objectStore(STORE)
    function read(key) {
      return new Promise((resolve, reject) => {
        const request = store.get(key)
        request.onsuccess = () => resolve(request.result)
        request.onerror = () => reject(request.error)
      })
    }
    const index = await read('vibe:projects')
    if (!Array.isArray(index)) return null
    const owners = await read('vibe:projectOwners')
    if (owners !== undefined && (!owners || Object.getPrototypeOf(owners) !== Object.prototype)) {
      throw new Error('Could not verify browser project ownership.')
    }
    if (index.length > 1000) throw new Error('Browser project list exceeds 1,000 entries.')
    const ids = new Set()
    for (const entry of index) {
      const id = entry?.id
      if (!validId(id)) continue
      if (!owners || !Object.hasOwn(owners, id) || (uid && owners[id] === uid)) ids.add(id)
    }
    return await action(ids, read)
  } finally {
    db.close()
  }
}

function summary(id, project) {
  if (project?.id !== id || typeof project.name !== 'string' || project.name.length > 256
    || !Number.isFinite(project.bpm) || !Array.isArray(project.tracks)
    || !Number.isSafeInteger(project.updatedAt) || project.updatedAt < 0) return null
  const { name, bpm, updatedAt } = project
  return { id, name, bpm, updatedAt, legacy: true, revision: String(updatedAt) }
}

export async function listLocal(uid) {
  return await withProjects(uid, async (ids, read) => {
    const results = []
    for (const id of ids) {
      const entry = summary(id, await read(`vibe:project:${id}`))
      if (entry) results.push(entry)
    }
    return results.sort((a, b) => b.updatedAt - a.updatedAt)
  }) ?? []
}

export async function openLocal(uid, id, revision) {
  const file = await withProjects(uid, async (ids, read) => {
    if (!ids.has(id)) return null
    const project = await read(`vibe:project:${id}`)
    const entry = summary(id, project)
    if (!entry || entry.revision !== revision) return null

    // The sample index is shared across accounts. A synced sample must belong
    // to this account. Only resolve IDs explicitly used in the selected song.
    let samples
    return importWeb(project, async (sampleId, maxBytes) => {
      if (!samples) {
        const index = await read('vibe:samples:index')
        samples = new Map()
        if (Array.isArray(index)) {
          for (const meta of index) {
            if (!validId(meta?.id)) continue
            const allowed = !meta.storagePath || (uid && meta.storagePath === `users/${uid}/samples/${meta.id}`)
            samples.set(meta.id, allowed && meta.source !== 'builtin' && !samples.has(meta.id))
          }
        }
      }
      if (!samples.get(sampleId)) return null
      const bytes = (await read(`vibe:sample:${sampleId}`))?.data
      if (!(bytes instanceof ArrayBuffer)) return null
      if (bytes.byteLength > maxBytes) throw new Error('Browser sample exceeds the audio size limit.')
      return new Uint8Array(bytes)
    })
  })
  if (!file) throw new Error('Browser project unavailable or changed. Refresh the list.')
  return file
}
