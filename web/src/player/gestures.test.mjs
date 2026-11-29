// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'
const { isFinger, pictureTap } = await import('./gestures.ts')

test('a finger and a pen are fingers; a mouse, a keyboard and a remote are not', () => {
  assert.equal(isFinger('touch'), true)
  assert.equal(isFinger('pen'), true)
  assert.equal(isFinger('mouse'), false)
  assert.equal(isFinger(''), false)
  assert.equal(isFinger(undefined), false)
})

test('a finger never pauses: it shows the controls, or hides them', () => {
  for (const pointerType of ['touch', 'pen']) {
    for (const hidden of [true, false]) for (const paused of [true, false]) for (const onBar of [true, false]) {
      assert.notEqual(pictureTap({ pointerType, hidden, paused, onBar }), 'toggle-play')
    }
    assert.equal(pictureTap({ pointerType, hidden: true, paused: false }), 'show')
    assert.equal(pictureTap({ pointerType, hidden: false, paused: false }), 'hide')
  }
})

test('the controls stay while the picture is paused or a menu is open', () => {
  assert.equal(pictureTap({ pointerType: 'touch', hidden: false, paused: true }), 'none')
  assert.equal(pictureTap({ pointerType: 'touch', hidden: false, paused: false, menuOpen: true }), 'none')
  assert.equal(pictureTap({ pointerType: 'touch', hidden: true, paused: true }), 'show')
})

test('a mouse plays and pauses, and brings a faded bar back when it clicks where the bar sits', () => {
  assert.equal(pictureTap({ pointerType: 'mouse', hidden: false, paused: false }), 'toggle-play')
  assert.equal(pictureTap({ pointerType: 'mouse', hidden: true, paused: false, onBar: false }), 'toggle-play')
  assert.equal(pictureTap({ pointerType: 'mouse', hidden: true, paused: false, onBar: true }), 'show')
  // Enter on the picture, or a script's click: no pointer at all.
  assert.equal(pictureTap({ pointerType: '', hidden: false, paused: true }), 'toggle-play')
})
