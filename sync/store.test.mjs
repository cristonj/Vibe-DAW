import assert from 'node:assert/strict'
import test from 'node:test'
import { createStore } from './format.mjs'
import { projectStore } from './store.mjs'

function fixture() {
  const docs = new Map()
  const audio = new Map()
  const downloads = []
  const io = {
    checkAccount() {},
    entries: () => docs.entries(),
    get: id => docs.get(id),
    async commit(id, check, record) {
      await check(docs.get(id))
      docs.set(id, record)
    },
    async upload(key, bytes) {
      assert.match(key, /^desktop-[0-9a-f]{64}$/)
      assert(bytes.length < 40 * 1024 * 1024)
      audio.set(key, bytes)
    },
    async download(key, limit) {
      downloads.push(key)
      if (!audio.has(key)) throw Object.assign(new Error('Missing'), { code: 'storage/object-not-found' })
      assert(audio.get(key).length <= limit)
      return audio.get(key)
    },
  }
  return { docs, audio, downloads, io, ...createStore(io) }
}

function wav(frames = 1000) {
  const pcm = Buffer.alloc(44 + frames * 2)
  pcm.write('RIFF')
  pcm.writeUInt32LE(pcm.length - 8, 4)
  pcm.write('WAVEfmt ', 8)
  pcm.writeUInt32LE(16, 16)
  pcm.writeUInt16LE(1, 20)
  pcm.writeUInt16LE(1, 22)
  pcm.writeUInt32LE(48000, 24)
  pcm.writeUInt32LE(96000, 28)
  pcm.writeUInt16LE(2, 32)
  pcm.writeUInt16LE(16, 34)
  pcm.write('data', 36)
  pcm.writeUInt32LE(frames * 2, 40)
  pcm.writeInt16LE(1000, 44)
  return pcm
}

const fresh = { id: null, revision: null }
const native = (samples = []) => ({
  format: 'vibe-project', version: 2, samples,
  project: { name: 'Song', bpm: 96, tracks: [{ sound: 'Audio', clips: samples.map((_, sample) => ({ sample })) }] },
})

test('preserves the native project version, meter and channel data on cloud save', async () => {
  const db = fixture()
  const file = native()
  file.version = 3
  file.insert_ids = [["af12345678345678"]]
  file.project.meter = [{ bar: 1, start: 0, numerator: 7, denominator: 8 }]
  file.project.tracks[0].automation = [{ target: 'pan', points: [{ beat: 1, value: 0.25 }] }]
  const saved = await db.save({ ...fresh, file })
  assert.deepEqual(await db.open(saved.id, saved.revision), file)
  file.version = 5
  await assert.rejects(db.save({ ...fresh, file }), /native Vibe project/)
})

test('small audio stays inline, identical saves advance the revision and stale edits fail', async () => {
  const db = fixture()
  const file = native([wav().toString('base64')])
  const first = await db.save({ ...fresh, file })
  assert.equal(first.legacy, false)
  assert.match(first.id, /^desktop-/)
  assert.match(first.revision, /^[0-9a-f]{64}$/)
  assert.deepEqual(await db.list(), [first])
  const record = db.docs.get(first.id)
  assert.deepEqual(Object.keys(record).sort(), ['bpm', 'data', 'name', 'schemaVersion', 'updatedAt'])
  assert.throws(() => JSON.parse(record.data)) // old web client skips this document
  assert.equal(db.audio.size, 0)
  assert.deepEqual(await db.open(first.id, first.revision), file)
  const second = await db.save({ ...first, file })
  assert.notEqual(first.revision, second.revision)
  await assert.rejects(db.open(first.id, first.revision), /changed/)
  await assert.rejects(db.save({ ...first, file }), /changed/)
  db.docs.delete(first.id)
  await assert.rejects(db.save({ ...second, file }), /deleted/)
  assert.equal(db.docs.size, 0)
})

test('chunked WAVs round-trip once per distinct chunk, corrupted audio aborts the open', async () => {
  const db = fixture()
  const large = wav(6 * 1024 * 1024).toString('base64')
  const file = native([large, large])
  const entry = await db.save({ ...fresh, file })
  assert.equal(db.audio.size, 2)
  assert.deepEqual(await db.open(entry.id, entry.revision), file)
  assert.equal(db.downloads.length, 2)
  db.audio.get(db.downloads[0])[5] ^= 1
  await assert.rejects(db.open(entry.id, entry.revision), /verification/)
})

test('a concurrent edit during upload wins and keeps its own audio', async () => {
  const db = fixture()
  const initial = await db.save({ ...fresh, file: native() })
  const winner = native([wav().toString('base64')])
  const upload = db.io.upload
  db.io.upload = async (...args) => {
    await db.save({ ...initial, file: winner })
    await upload(...args)
  }
  await assert.rejects(db.save({ ...initial, file: native([wav(500000).toString('base64')]) }), /changed/)
  const [current] = await db.list()
  assert.deepEqual(await db.open(current.id, current.revision), winner)
})

test('web projects stay read-only, recover existing audio and omit missing or unsafe references', async () => {
  const db = fixture()
  const project = {
    name: 'Old', bpm: 104, tracks: [{ kind: 'audio', clips:
      ['s-kick', 's-missing', '../escape', 's-kick'].map(sampleId => ({
        type: 'audio', sampleId, storagePath: 'users/other/samples/private',
      })) }],
  }
  const record = { schemaVersion: 1, name: 'Old', updatedAt: 1, bpm: 104, data: JSON.stringify(project) }
  db.docs.set('desktop-collision', record)
  db.audio.set('s-kick', new Uint8Array(wav()))
  const [entry] = await db.list()
  assert(entry.legacy)
  const result = await db.open(entry.id, entry.revision)
  assert.equal(result.version, 1)
  assert.equal(result.project.tracks[0].clips.length, 4)
  assert.deepEqual(result.samples, [{ meta: { id: 's-kick' }, data: wav().toString('base64') }])
  assert.deepEqual(db.downloads, ['s-kick', 's-missing'])
  await assert.rejects(db.save({ ...entry, file: native() }), /changed/)
  db.io.download = async () => { throw new Error('Offline') }
  await assert.rejects(db.open(entry.id, entry.revision), /Offline/)
  record.data = JSON.stringify({ ...project, bpm: 99 })
  await assert.rejects(db.open(entry.id, entry.revision), /changed/)
})

test('unsafe paths, malformed saves and oversized Firestore payloads fail before writes', async () => {
  const db = fixture()
  assert.throws(() => projectStore(null, 'some/other'), /account/)
  await assert.rejects(db.open('../prefs/main', 'x'), /ID/)
  await assert.rejects(db.save({ ...fresh, file: native(['%%%']) }), /audio/)
  await assert.rejects(db.save({ ...fresh, file: { ...native(), version: 1 } }), /native/)
  const file = native()
  file.project.tracks[0].name = 'あ'.repeat(300000)
  await assert.rejects(db.save({ ...fresh, file }), /900 KB/)
  assert.equal(db.docs.size + db.audio.size, 0)
})

test('reader floor, optional metadata and insert IDs survive inline and chunked audio', async () => {
  for (const [version, minReader] of [[5, 5], [6, 6], [300, 5], [300, 6]]) {
    const db = fixture()
    const file = native([wav(version === 5 ? 10 : 400000).toString('base64')])
    file.version = version
    file.min_reader = minReader
    file.project.extensions = { 'org.example.score': { layers: [true, null, 1] } }
    file.insert_ids = [['deafbeef12345678']]
    const saved = await db.save({ ...fresh, file })
    assert.deepEqual(await db.open(saved.id, saved.revision), file)
    file.min_reader = version === 5 ? 6 : 7
    await assert.rejects(db.save({ ...saved, file }), /native Vibe project/)
    file.min_reader = minReader
    assert.deepEqual(await db.open(saved.id, saved.revision), file)
  }
})
