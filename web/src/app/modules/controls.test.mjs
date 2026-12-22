// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { actionOfCommand, actionsOf, leavesView, stoppedBy, takesAction } from './controls.ts'

test('a list keeps the words the app knows, once, and no more than it reads', () => {
  assert.deepEqual(actionsOf(['play', 'eject', 7, 'play', 'stop']), ['play', 'stop'])
  assert.deepEqual(actionsOf('play'), [])
  assert.deepEqual(actionsOf([...Array(32).fill('x'), 'play']), [])
})

test('what was said counts; nothing said keeps what there was; an empty list takes nothing', () => {
  assert.equal(takesAction(null, true, 'next'), true)
  assert.equal(takesAction(null, false, 'next'), false)
  assert.equal(takesAction([], true, 'next'), false)
  assert.equal(takesAction(['next'], false, 'next'), true)
  assert.equal(takesAction(['next'], true, 'pause'), false)
})

test('a remote’s commands as a view’s actions', () => {
  assert.deepEqual(actionOfCommand({ type: 'resume' }), { action: 'play' })
  assert.deepEqual(actionOfCommand({ type: 'seek', bySec: -10 }), { action: 'skip', value: -10 })
  assert.deepEqual(actionOfCommand({ type: 'seek', positionSec: 4 }), { action: 'seek', value: 4 })
  assert.deepEqual(actionOfCommand({ type: 'volume', level: 0.5 }), { action: 'volume', value: 0.5 })
  assert.equal(actionOfCommand({ type: 'subtitle' }), null)
})

test('a refusal or no answer keeps the view; anything else closes it', () => {
  assert.equal(stoppedBy('refused'), 'refused')
  assert.equal(stoppedBy('silent'), 'silent')
  assert.equal(stoppedBy(true), 'close')
  assert.equal(stoppedBy(false), 'close')
})

test('the view’s own history entries don’t leave it; another address does', () => {
  const at = { pathname: '/views/m/v', search: '?item=1' }
  assert.equal(leavesView(at, { ...at }), false)
  assert.equal(leavesView(at, { ...at, search: '?item=2' }), true)
  assert.equal(leavesView(at, { pathname: '/', search: '' }), true)
})
