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

const { sideOf, tapRun, DOUBLE_TAP_MS, SKIP_SECONDS } = await import('./gestures.ts')

test('the picture is three thirds', () => {
  assert.equal(sideOf(0.1), 'left'); assert.equal(sideOf(0.5), 'middle'); assert.equal(sideOf(0.9), 'right')
})

test('a single tap is a single tap', () => {
  const a = tapRun(null, { at: 1000, side: 'left', hidden: true })
  assert.equal(a.skip, 0); assert.equal(a.restoreHidden, null); assert.equal(a.run.hiddenBefore, true)
  // The next one comes too late to be a double tap.
  const b = tapRun(a.run, { at: 1000 + DOUBLE_TAP_MS + 1, side: 'left', hidden: false })
  assert.equal(b.skip, 0); assert.equal(b.run.count, 1); assert.equal(b.run.hiddenBefore, false)
})

test('a double tap on a side skips, and puts the controls back as they were', () => {
  for (const [side, dir] of [['left', -1], ['right', 1]]) for (const hidden of [true, false]) {
    const a = tapRun(null, { at: 0, side, hidden })
    const b = tapRun(a.run, { at: 200, side, hidden: !hidden })
    assert.equal(b.skip, dir); assert.equal(b.total, SKIP_SECONDS); assert.equal(b.restoreHidden, hidden)
  }
})

test('more taps in the run skip more, and leave the controls alone', () => {
  let s = tapRun(null, { at: 0, side: 'right', hidden: true })
  s = tapRun(s.run, { at: 200, side: 'right', hidden: false })
  s = tapRun(s.run, { at: 400, side: 'right', hidden: true })
  assert.equal(s.skip, 1); assert.equal(s.total, 2 * SKIP_SECONDS); assert.equal(s.restoreHidden, null)
  s = tapRun(s.run, { at: 600, side: 'right', hidden: true })
  assert.equal(s.total, 3 * SKIP_SECONDS)
})

test('the middle has no double tap, and neither have two different sides', () => {
  const a = tapRun(null, { at: 0, side: 'middle', hidden: true })
  assert.equal(tapRun(a.run, { at: 100, side: 'middle', hidden: false }).skip, 0)
  const l = tapRun(null, { at: 0, side: 'left', hidden: true })
  assert.equal(tapRun(l.run, { at: 100, side: 'right', hidden: false }).skip, 0)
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
