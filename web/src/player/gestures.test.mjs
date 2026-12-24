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

const { sideOf, tapRun, DOUBLE_TAP_MS, MORE_TAPS_MS, BACK_SECONDS, FORWARD_SECONDS } = await import('./gestures.ts')
const taps = (...all) => all.reduce((step, [at, side]) => tapRun(step?.run ?? null, { at, side }), null)

test('the picture is three thirds', () => {
  assert.equal(sideOf(0.1), 'left'); assert.equal(sideOf(0.5), 'middle'); assert.equal(sideOf(0.9), 'right')
})

test('a single tap is a single tap, and so is one that comes too late', () => {
  assert.equal(taps([1000, 'left']).skip, 0)
  const late = taps([1000, 'left'], [1000 + DOUBLE_TAP_MS + 1, 'left'])
  assert.equal(late.skip, 0); assert.equal(late.run.count, 1)
})

test('a double tap on a side skips, and the controls go', () => {
  for (const [side, dir, secs] of [['left', -1, BACK_SECONDS], ['right', 1, FORWARD_SECONDS]]) {
    const step = taps([0, side], [200, side])
    assert.equal(step.skip, dir); assert.equal(step.total, secs); assert.equal(step.by, dir * secs); assert.equal(step.begins, true)
  }
})

test('while it skips, each more tap adds another step, with a little longer to make it', () => {
  const three = taps([0, 'right'], [200, 'right'], [200 + MORE_TAPS_MS, 'right'])
  assert.equal(three.skip, 1); assert.equal(three.total, 2 * FORWARD_SECONDS); assert.equal(three.begins, false)
  assert.equal(taps([0, 'right'], [200, 'right'], [400, 'right'], [600, 'right']).total, 3 * FORWARD_SECONDS)
  assert.equal(taps([0, 'right'], [200, 'right'], [201 + MORE_TAPS_MS, 'right']).skip, 0)
})

test('while it skips, one tap on the other side turns round and counts anew', () => {
  const back = taps([0, 'right'], [200, 'right'], [400, 'right'], [800, 'left'])
  assert.equal(back.skip, -1); assert.equal(back.total, BACK_SECONDS)
})

test('the middle has no double tap, and neither have two different sides', () => {
  assert.equal(taps([0, 'middle'], [100, 'middle']).skip, 0)
  assert.equal(taps([0, 'left'], [100, 'right']).skip, 0)
  assert.equal(taps([0, 'right'], [100, 'right'], [200, 'middle']).skip, 0)
})

const { cueLift } = await import('./gestures.ts')

test('subtitles sit three lines up, and higher while a tall bar shows', () => {
  assert.equal(cueLift(false, 150, 21, 390), 3)
  assert.equal(cueLift(true, 96, 45, 1080), 3)
  assert.equal(cueLift(true, 150, 21, 390), 8)
  // Never off the top of a small picture.
  assert.equal(cueLift(true, 400, 21, 200), 5)
  assert.equal(cueLift(true, 150, 0, 390), 3)
})
