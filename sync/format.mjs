import { webProject } from './web-project.mjs'

const SCHEMA = 'vibe-desktop-2'
// The web client tries JSON.parse on *every* project. Its loader skips non-JSON.
const PREFIX = 'vibe-desktop-2:'
const MAX_DATA = 900_000
const MAX_FILE = 256 * 1024 * 1024
const MAX_SAMPLE = MAX_FILE / 2
const MAX_SAMPLES = 4096
// A multiple of three bytes keeps base64 chunks independently decodable.
const CHUNK = 12 * 1024 * 1024
const CHUNK_CHARS = CHUNK / 3 * 4
const encoder = new TextEncoder()
const conflict = () => new Error('Cloud project changed or was deleted. Refresh the list or save a new copy.')

export function validId(id) {
  return typeof id === 'string' && id.length > 0 && id !== '.' && id !== '..' &&
    !/[\/\\\x00-\x1f]/.test(id) && encoder.encode(id).length <= 512
}

async function digest(bytes) {
  const hash = await crypto.subtle.digest('SHA-256', bytes)
  return Array.from(new Uint8Array(hash), b => b.toString(16).padStart(2, '0')).join('')
}

function encode(bytes) {
  if (bytes.toBase64) return bytes.toBase64()
  const parts = []
  for (let i = 0; i < bytes.length; i += 24576) {
    parts.push(btoa(String.fromCharCode(...bytes.subarray(i, i + 24576))))
  }
  return parts.join('')
}

function decode(text) {
  if (Uint8Array.fromBase64) return Uint8Array.fromBase64(text)
  const binary = atob(text)
  const bytes = new Uint8Array(binary.length)
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i)
  return bytes
}

function desktop(id, record) {
  return id.startsWith('desktop-') && record.schemaVersion === SCHEMA &&
    typeof record.data === 'string' && record.data.startsWith(PREFIX)
}

async function describe(id, record) {
  if (!validId(id)) throw new Error('Invalid cloud project ID.')
  if (!record) throw conflict()
  const { name, bpm, updatedAt, schemaVersion, data } = record
  // Web saves have no nonce. Hash the actual data so same-millisecond edits count.
  const revision = await digest(encoder.encode(JSON.stringify([id, name, bpm, updatedAt, schemaVersion, data])))
  return {
    id, name: typeof name === 'string' ? name : 'Untitled',
    bpm: Number.isFinite(bpm) ? bpm : 0,
    updatedAt: Number.isSafeInteger(updatedAt) ? updatedAt : 0,
    revision, legacy: !desktop(id, record),
  }
}

function checkSize(size) {
  if (size > MAX_FILE) throw new Error('Project exceeds the 256 MiB file limit.')
}

function dataSize(data) {
  const size = encoder.encode(data).length
  if (size > MAX_DATA) throw new Error('Project metadata exceeds the 900 KB cloud limit. Save locally.')
  return size
}

// Keep the storage envelope stable. Newer song writers may explicitly
// target reader 5 or 6 when their additions live in project.extensions or
// stay within that reader's limits.
function compatible(version, minReader) {
  if (!Number.isInteger(version) || version < 2 || version > 0xffffffff) return false
  return version < 5
    ? minReader === undefined || (Number.isInteger(minReader) && minReader >= 2 && minReader <= version)
    : Number.isInteger(minReader) && minReader >= 5 && minReader <= Math.min(version, 6)
}

async function pack(file) {
  const { project, samples } = file
  if (file.format !== 'vibe-project' || !compatible(file.version, file.min_reader) ||
      typeof project?.name !== 'string' || !Number.isFinite(project.bpm) ||
      !Array.isArray(project.tracks) || !Array.isArray(samples) || samples.length > MAX_SAMPLES) {
    throw new Error('Expected a native Vibe project.')
  }
  if (project.name.length > 200) throw new Error('Shorten the cloud project name to 200 characters.')
  const nonce = crypto.randomUUID()
  // Keep top-level fields (notably insert_ids) when replacing audio with references.
  const { format, samples: audio, ...header } = file
  const serialize = entries => PREFIX + JSON.stringify({ ...header, nonce, samples: entries })
  let data = serialize([])
  let size = dataSize(data)
  for (const sample of samples) {
    if (typeof sample !== 'string' || !sample.length || sample.length % 4 ||
        !/^[A-Za-z0-9+/]+={0,2}$/.test(sample)) {
      throw new Error('Invalid project audio.')
    }
    const padding = sample.endsWith('==') ? 2 : sample.endsWith('=') ? 1 : 0
    if (sample.length / 4 * 3 - padding > MAX_SAMPLE) throw new Error('Sample exceeds 128 MiB.')
    size += sample.length + 3
  }
  checkSize(size)
  const chunks = new Map()
  if (size <= MAX_DATA) {
    data = serialize(samples)
  } else {
    const refs = []
    for (const sample of samples) {
      const keys = []
      for (let i = 0; i < sample.length; i += CHUNK_CHARS) {
        const part = sample.slice(i, i + CHUNK_CHARS)
        const key = 'desktop-' + await digest(decode(part))
        chunks.set(key, part)
        keys.push(key)
      }
      refs.push(keys)
    }
    data = serialize(refs)
    dataSize(data)
  }
  const record = {
    schemaVersion: SCHEMA, data, name: project.name, bpm: project.bpm, updatedAt: Date.now(),
  }
  return { record, chunks }
}

async function unpack(data, download) {
  const { nonce, version = 2, samples, ...header } = JSON.parse(data.slice(PREFIX.length))
  if (!compatible(version, header.min_reader)) throw new Error('Unsupported project version.')
  if (!Array.isArray(samples) || samples.length > MAX_SAMPLES) throw new Error('Invalid audio index.')
  const file = { ...header, format: 'vibe-project', version, samples: [] }
  let size = encoder.encode(JSON.stringify(file)).length
  const cache = new Map()
  for (const entry of samples) {
    if (typeof entry === 'string') {
      size += entry.length + 3
      checkSize(size)
      file.samples.push(entry)
      continue
    }
    if (!Array.isArray(entry) || !entry.length || entry.length > Math.ceil(MAX_SAMPLE / CHUNK)) {
      throw new Error('Invalid audio reference.')
    }
    const parts = []
    size += 3
    for (const key of entry) {
      if (typeof key !== 'string' || !/^desktop-[a-f0-9]{64}$/.test(key)) throw new Error('Invalid audio key.')
      if (!cache.has(key)) {
        const bytes = await download(key, CHUNK)
        if (!bytes.length || bytes.length > CHUNK || 'desktop-' + await digest(bytes) !== key) {
          throw new Error('Cloud audio failed verification.')
        }
        cache.set(key, encode(bytes))
      }
      const part = cache.get(key)
      size += part.length
      checkSize(size)
      parts.push(part)
    }
    file.samples.push(parts.join(''))
  }
  return file
}

export async function importWeb(data, download, maxSampleBytes = MAX_SAMPLE) {
  const raw = typeof data === 'string' ? JSON.parse(data) : data
  if (!Array.isArray(raw?.tracks) || !Number.isFinite(raw.bpm)) throw new Error('Invalid web project.')
  const project = webProject(raw)
  const ids = new Set()
  // Native import uses clip samples and its own drum sounds. Ignore arbitrary
  // URLs, storagePath fields and any audio unrelated to the selected project.
  for (const track of project.tracks) {
    for (const clip of track.clips ?? []) {
      if (clip.type === 'audio' && validId(clip.sampleId)) ids.add(clip.sampleId)
    }
  }
  if (ids.size > MAX_SAMPLES) throw new Error('Too many web samples.')
  const file = { format: 'vibe-project', version: 1, project, samples: [] }
  let size = encoder.encode(JSON.stringify(file)).length
  checkSize(size)
  for (const id of ids) {
    let bytes
    try {
      bytes = await download(id, maxSampleBytes)
    } catch (error) {
      // Only confirmed missing audio becomes a missing-clip cue in the importer.
      if (error.code === 'storage/object-not-found') continue
      throw error
    }
    if (!bytes?.length) continue
    const sample = { meta: { id }, data: '' }
    size += encoder.encode(JSON.stringify(sample)).length + 1 + 4 * Math.ceil(bytes.length / 3)
    checkSize(size)
    sample.data = encode(bytes)
    file.samples.push(sample)
  }
  return file
}

export function createStore(io) {
  return {
    async list() {
      const items = new Map()
      for await (const [id, record] of io.entries()) {
        items.set(id, await describe(id, record))
        if (items.size > 1000) throw new Error('Cloud project list exceeds 1,000 entries.')
      }
      io.checkAccount()
      return [...items.values()].sort((a, b) => b.updatedAt - a.updatedAt)
    },
    async open(id, revision) {
      io.checkAccount()
      if (!validId(id)) throw new Error('Invalid cloud project ID.')
      const record = await io.get(id)
      const item = await describe(id, record)
      if (item.revision !== revision) throw conflict()
      const file = item.legacy
        ? await importWeb(record.data, io.download, 40 * 1024 * 1024)
        : await unpack(record.data, io.download)
      io.checkAccount()
      return file
    },
    async save({ id, revision, file }) {
      io.checkAccount()
      const fresh = id === null && revision === null
      if (fresh) id = 'desktop-' + crypto.randomUUID()
      if (!validId(id) || !id.startsWith('desktop-')) throw new Error('Web projects are read-only. Save a new copy.')
      async function check(current) {
        if (fresh && !current) return
        if (fresh || !current || !desktop(id, current) || (await describe(id, current)).revision !== revision) {
          throw conflict()
        }
      }
      const { record, chunks } = await pack(file)
      // Preflight before large uploads, then re-check inside the transaction.
      // Retried transactions never upload or mutate any audio.
      if (chunks.size && !fresh) await check(await io.get(id))
      for (const [key, part] of chunks) await io.upload(key, decode(part))
      await io.commit(id, check, record)
      io.checkAccount()
      return describe(id, record)
    },
  }
}
