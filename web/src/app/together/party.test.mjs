// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'
import { added, allowed, correct, inviteIn, mayPlay, moved, queueWindow, removed, roomPlace, tidyCode, whole } from './party.ts'

const limits = { driftStillSec: 0.1, driftSettledSec: 0.05, driftSeekSec: 2, driftRate: 0.05 }

test('parties are off until the server says otherwise', () => {
  for (const info of [null, undefined, {}, { enabled: false, canStart: true, canJoin: true }]) assert.deepEqual(allowed(info), { on: false, start: false, join: false })
  assert.deepEqual(allowed({ enabled: true, canStart: false, canJoin: true }), { on: true, start: false, join: true })
})
test('nothing plays for a member who is blocked, out of time or told no title', () => {
  const room = { blocked: false, timeUp: false, state: { itemId: '1' } }
  assert.equal(mayPlay(room), true)
  assert.equal(mayPlay({ ...room, blocked: true }), false)
  assert.equal(mayPlay({ ...room, timeUp: true }), false)
  assert.equal(mayPlay({ ...room, state: {} }), false)
  assert.equal(mayPlay({ state: { itemId: '1' } }), false)
})
test('the place runs only from atMs', () => {
  const s = { paused: false, waiting: false, positionSec: 10, atMs: 1000, rate: 2 }
  assert.equal(roomPlace(s, 500).at, 10)
  assert.equal(roomPlace(s, 500).startsInMs, 500)
  assert.equal(roomPlace(s, 3000).at, 14)
  assert.equal(roomPlace({ ...s, paused: true }, 3000).running, false)
})
test('drift is nudged, and far off jumps', () => {
  assert.deepEqual(correct(10.05, 10, true, 1, false, limits), { rate: 1, nudging: false })
  assert.equal(correct(10.5, 10, true, 1, false, limits).rate, 0.95)
  assert.equal(correct(9.5, 10, true, 1, false, limits).rate, 1.05)
  assert.equal(correct(20, 10, true, 1, false, limits).seek, 10)
  assert.equal(correct(10.5, 10, false, 1, false, limits).seek, 10)
})
test('the queue keeps what plays', () => {
  assert.deepEqual(moved(['a', 'b', 'c'], 1, 0, 1), { queue: ['b', 'a', 'c'], index: 0 })
  assert.equal(removed(['a', 'b'], 1, 1), null)
  assert.deepEqual(removed(['a', 'b'], 1, 0), { queue: ['b'], index: 0 })
  assert.deepEqual(added(['a', 'b'], 0, 'x', 'now', 3), { queue: ['a', 'x', 'b'], index: 1 })
  assert.equal(added(['a'], 0, 'x', 'end', 1), null)
  assert.deepEqual(queueWindow(['a', 'b', 'c', 'd'], 3, 2), { queue: ['c', 'd'], index: 1 })
  assert.equal(whole(['a', '']), false)
})
test('codes and links', () => {
  assert.equal(tidyCode(' ab-c 12z'), 'ABC12Z')
  assert.equal(inviteIn('#invite=s3'), 's3')
  assert.equal(inviteIn(''), '')
})
