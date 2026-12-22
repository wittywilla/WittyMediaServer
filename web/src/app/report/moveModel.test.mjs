// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { mayMove, moveStep, startMoving } from './moveModel.ts'

const view = { path: '/a', movable: true, ask: false, files: 1, bytes: 1, options: [], apart: [] }
const choice = { choice: 'custom', path: '/b' }
const checked = { choice, target: { path: '/b', current: false } }

test('only a checked folder, for the choice as it is, may be moved to', () => {
  assert.equal(mayMove(view, choice, checked), true)
  assert.equal(mayMove(view, choice, null), false)
  assert.equal(mayMove(view, { choice: 'custom', path: '/c' }, checked), false)
  assert.equal(mayMove(view, choice, { choice, target: { path: '/b', current: false, problem: 'full' } }), false)
  assert.equal(mayMove(view, choice, { choice, target: { path: '/b', current: true } }), false)
  assert.equal(mayMove({ ...view, movable: false }, choice, checked), false)
  assert.equal(mayMove({ ...view, waiting: '/c' }, choice, checked), false)
})

test('a move is done when the data is where it was sent', () => {
  let s = startMoving('/b', view)
  s = moveStep(s, null)
  s = moveStep(s, { moving: true, done: 1, total: 2 })
  assert.equal(s.phase, 'copying')
  assert.equal(moveStep(s, { moving: false, path: '/b' }).phase, 'done')
})

test('a move fails when the server is back with the data where it was', () => {
  const s = moveStep(startMoving('/b', view), null)
  const after = moveStep(s, { moving: false, path: '/a', last: { from: '/a', to: '/b', ok: false, files: 0, bytes: 0, error: 'no room' } })
  assert.equal(after.phase, 'failed')
  assert.equal(after.error, 'no room')
})

test('an answer from before the restart changes nothing', () => {
  const last = { from: '/x', to: '/a', ok: false, files: 0, bytes: 0 }
  const s = startMoving('/b', { ...view, last })
  assert.equal(moveStep(s, { moving: false, path: '/a', last }).phase, 'restarting')
})
