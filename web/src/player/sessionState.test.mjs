// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'

const { positionState } = await import('./sessionState.ts')

test('the place told to the lock screen is always inside the length', () => {
  assert.deepEqual(positionState(30, 100, 1), { duration: 100, playbackRate: 1, position: 30 })
  assert.equal(positionState(130, 100, 1).position, 100)
  assert.equal(positionState(-4, 100, 2).position, 0)
  assert.equal(positionState(5, 100, 0).playbackRate, 1)
})

test('no length, no position: live TV and a film not open yet', () => {
  assert.equal(positionState(5, 0, 1), null)
  assert.equal(positionState(5, Infinity, 1), null)
  assert.equal(positionState(NaN, 100, 1), null)
})
