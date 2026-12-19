import assert from 'node:assert/strict'
import test from 'node:test'
import { listLocal, openLocal } from './legacy.mjs'

function install(t, factory) {
  const original = globalThis.indexedDB
  globalThis.indexedDB = factory
  t.after(() => {
    if (original) globalThis.indexedDB = original
    else delete globalThis.indexedDB
  })
}

function fixture(t, values) {
  const state = { reads: [], closed: 0 }
  const store = {
    get(key) {
      state.reads.push(key)
      const request = { result: structuredClone(values[key]) }
      queueMicrotask(() => request.onsuccess())
      return request
    },
  }
  const db = {
    objectStoreNames: { contains: key => key === 'keyval' },
    transaction(name, mode) {
      assert.equal(name, 'keyval')
      assert.equal(mode, 'readonly')
      return { objectStore: () => store }
    },
    close() { state.closed++ },
  }
  install(t, {
    databases: async () => [{ name: 'keyval-store' }],
    open(name) {
      assert.equal(name, 'keyval-store')
      const request = { result: db }
      queueMicrotask(() => request.onsuccess())
      return request
    },
  })
  return state
}

const project = (id, updatedAt) => ({ id, name: id, bpm: 105, updatedAt, tracks: [] })

test('empty profiles do not create a new database', async t => {
  const factory = { databases: async () => [] }
  install(t, factory)
  assert.deepEqual(await listLocal(null), [])
  await assert.rejects(openLocal('user', 'song', '10'))
  let aborted = false
  delete factory.databases
  factory.open = () => {
    const request = { transaction: { abort() { aborted = true } } }
    queueMicrotask(() => request.onupgradeneeded())
    return request
  }
  assert.deepEqual(await listLocal('user'), [])
  assert.equal(aborted, true)
})

test('only indexed ownerless and matching projects, with fresh owner and revision checks', async t => {
  const values = {
    'vibe:projects': ['guest', 'mine', 'other', 'mine', 'bad'].map(id => ({ id })),
    'vibe:projectOwners': { mine: 'user', other: 'stranger' },
    'vibe:project:guest': project('guest', 1),
    'vibe:project:mine': project('mine', 2),
    'vibe:project:other': project('other', 3),
    'vibe:project:unlisted': project('unlisted', 4),
    'vibe:project:bad': project('other', 5),
  }
  const state = fixture(t, values)
  assert.deepEqual((await listLocal(null)).map(p => p.id), ['guest'])
  const entries = await listLocal('user')
  assert.deepEqual(entries.map(p => p.id), ['mine', 'guest'])
  assert.deepEqual(entries[0], { id: 'mine', name: 'mine', bpm: 105, updatedAt: 2, legacy: true, revision: '2' })
  await assert.rejects(openLocal('user', 'unlisted', '4'))
  await assert.rejects(openLocal('user', 'mine', '1'))
  values['vibe:projectOwners'].mine = 'stranger'
  await assert.rejects(openLocal('user', 'mine', '2'))
  await assert.rejects(openLocal('user', 'other', '3'))
  assert(!state.reads.includes('vibe:project:other'))
  assert(!state.reads.includes('vibe:project:unlisted'))
  values['vibe:projectOwners'] = []
  await assert.rejects(listLocal('user'))
  assert.equal(state.closed, 7)
})

test('recovers only referenced audio and native music fields, never account data or code', async t => {
  const privateData = 'never-export'
  const ids = ['local', 'synced', 'other', 'unindexed', 'missing', 'builtin', 'local']
  const bytes = { data: Uint8Array.of(1, 2, 3).buffer }
  const cue = { start: 1, kind: 'lyric', text: 'Hello' }
  const note = { pitch: 60, duration: 1, velocity: 0.5, start: 0 }
  const clip = { type: 'audio', pitch: -2, offset: 1, start: 2, length: 3, reverse: true,
    fadeIn: 0.5, fadeOut: 0.3, gainDb: -1, muted: false, loop: true }
  const song = {
    ...project('song', 3), chat: [privateData], token: privateData,
    key: { root: 'C', scale: 'minor' }, master: { volumeDb: -3, effects: [privateData] }, swing: privateData,
    loop: { enabled: true, start: 1, end: 16 },
    tracks: [
      { kind: 'audio', clips: ids.map(sampleId => ({ ...clip, sampleId, apiKey: privateData })) },
      { kind: 'instrument', instrument: { preset: 'bass', code: privateData },
        clips: [{ type: 'midi', notes: [{ ...note, extra: privateData }] }] },
    ],
    annotations: [cue],
  }
  const state = fixture(t, {
    'vibe:projects': [{ id: 'song' }],
    'vibe:project:song': song,
    'vibe:samples:index': [
      { id: 'local', prompt: privateData },
      { id: 'synced', storagePath: 'users/user/samples/synced' },
      { id: 'other', storagePath: 'users/stranger/samples/other' },
      { id: 'builtin', source: 'builtin' },
      { id: 'unused' }, { id: 'missing' },
    ],
    'vibe:sample:local': bytes,
    'vibe:sample:synced': bytes,
    'vibe:sample:other': bytes,
    'vibe:sample:unused': bytes,
  })
  const file = await openLocal('user', 'song', '3')
  assert.equal(file.format, 'vibe-project')
  assert.equal(file.version, 1)
  assert.deepEqual(file.project.tracks[0].clips[0], { ...clip, sampleId: 'local' })
  assert.deepEqual(file.project.tracks[1].clips[0].notes, [note])
  assert.deepEqual(file.project.tracks[1].instrument, { preset: 'bass' })
  assert.deepEqual(file.project.annotations, [cue])
  assert.deepEqual(file.project.loop, song.loop)
  assert.deepEqual(file.project.key, song.key)
  assert.deepEqual(file.project.master, { volumeDb: -3 })
  assert.equal(JSON.stringify(file).includes(privateData), false)
  assert.deepEqual(file.samples, ['local', 'synced'].map(id => ({ meta: { id }, data: 'AQID' })))
  assert.deepEqual(state.reads, ['vibe:projects', 'vibe:projectOwners', 'vibe:project:song',
    'vibe:samples:index', 'vibe:sample:local', 'vibe:sample:synced', 'vibe:sample:missing'])
  const guest = await openLocal(null, 'song', '3')
  assert.deepEqual(guest.samples.map(sample => sample.meta.id), ['local'])
})

test('rejects oversized collections before reading any audio', async t => {
  const values = { 'vibe:projects': Array(1001).fill({ id: 'song' }) }
  const state = fixture(t, values)
  await assert.rejects(listLocal('user'), /1,000/)
  values['vibe:projects'] = [{ id: 'song' }]
  values['vibe:project:song'] = { ...project('song', 1), tracks: [{ clips: Array(4097).fill({}) }] }
  await assert.rejects(openLocal('user', 'song', '1'), /clip list/)
  assert(!state.reads.includes('vibe:samples:index'))
})
