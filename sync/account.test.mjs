import assert from 'node:assert/strict'
import test from 'node:test'
import { COLLECTIONS, deleteAccount } from './account.mjs'

function account(fail) {
  const calls = []
  const left = { projects: 900, samples: 3, library: 0 }
  const run = name => async () => {
    calls.push(name)
    if (fail === name) throw new Error(name)
  }
  return {
    calls, left,
    confirm: run('confirm'), mark: run('mark'), audio: run('audio'), documents: run('documents'), user: run('user'),
    async page(name) {
      await run(name)()
      const count = Math.min(400, left[name])
      left[name] -= count
      return count
    },
  }
}

test('signs in again, blocks new writes, clears everything and removes the sign-in last', async () => {
  const io = account()
  const steps = []
  await deleteAccount(io, text => steps.push(text))
  assert.deepEqual(io.calls.slice(0, 3), ['confirm', 'mark', 'audio'])
  assert.deepEqual(io.calls.slice(-2), ['documents', 'user'])
  assert.deepEqual(io.left, { projects: 0, samples: 0, library: 0 })
  assert.deepEqual([...new Set(io.calls)].filter(name => COLLECTIONS.includes(name)), COLLECTIONS)
  assert.equal(steps.length, 3)
})

test('a canceled sign-in deletes nothing', async () => {
  const io = account('confirm')
  await assert.rejects(deleteAccount(io), /confirm/)
  assert.deepEqual(io.calls, ['confirm'])
})

test('a failure keeps the sign-in, so deleting again can finish', async () => {
  for (const at of ['mark', 'audio', 'projects', 'documents']) {
    const io = account(at)
    await assert.rejects(deleteAccount(io))
    assert(!io.calls.includes('user'))
  }
})
