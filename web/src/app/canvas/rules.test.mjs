// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { canvasBlocked, fitRange, parseClock } from './rules.ts'

const plain = { reducedMotion: false, saveData: false, weak: false, off: false }

test('a canvas gives way to less motion, counted data, a small machine and a limited viewer', () => {
  assert.equal(canvasBlocked(plain), '')
  assert.equal(canvasBlocked({ ...plain, reducedMotion: true }), 'motion')
  assert.equal(canvasBlocked({ ...plain, saveData: true }), 'data')
  assert.equal(canvasBlocked({ ...plain, weak: true }), 'weak')
  assert.equal(canvasBlocked(plain, { limited: true }), 'away')
})

test('times are read as seconds or as a clock', () => {
  assert.equal(parseClock('1:30'), 90)
  assert.equal(parseClock('1:02:03'), 3723)
  assert.equal(parseClock('1:99'), null)
})

test('a part stays inside its video and its limits', () => {
  assert.deepEqual(fitRange({ start: 9, end: 6 }, 'start', 20, 2, 15), { start: 4, end: 6 })
  assert.deepEqual(fitRange({ start: 18, end: 24 }, 'both', 20, 2, 15), { start: 14, end: 20 })
})
