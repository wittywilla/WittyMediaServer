// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { compressorFor, hoursEnd, inHours, minutesOf, quietFrom, quietNow } from './quietHours.ts'

const at = (h, m = 0, day = 10) => new Date(2026, 5, day, h, m)

test('times are read, and anything else is not', () => {
  assert.equal(minutesOf('00:00'), 0)
  assert.equal(minutesOf('7:05'), 425)
  assert.equal(minutesOf('23:59'), 1439)
  for (const bad of ['', '24:00', '12:60', '12', 'noon', null, 7]) assert.equal(minutesOf(bad), null)
})

test('nothing kept, or something broken, is off with the usual times', () => {
  assert.deepEqual(quietFrom(null), { on: false, from: '22:00', to: '07:00' })
  assert.deepEqual(quietFrom({ on: 'yes', from: 'x', to: '06:30' }), { on: false, from: '22:00', to: '06:30' })
  assert.deepEqual(quietFrom({ on: true, from: '23:00', to: '08:00' }), { on: true, from: '23:00', to: '08:00' })
})

test('hours that cross midnight', () => {
  const inside = (h, m = 0) => inHours(h * 60 + m, '22:00', '07:00')
  for (const h of [22, 23, 0, 3, 6]) assert.equal(inside(h), true, String(h))
  assert.equal(inside(6, 59), true)
  for (const h of [7, 12, 21]) assert.equal(inside(h), false, String(h))
  assert.equal(inside(21, 59), false)
})

test('hours inside one day, and no hours', () => {
  assert.equal(inHours(13 * 60, '13:00', '15:00'), true)
  assert.equal(inHours(15 * 60, '13:00', '15:00'), false)
  assert.equal(inHours(0, '13:00', '15:00'), false)
  assert.equal(inHours(600, '10:00', '10:00'), false)
})

test('off until chosen, and turned off for this time only', () => {
  const q = { on: true, from: '22:00', to: '07:00' }
  assert.equal(quietNow(at(23), { ...q, on: false }), false)
  assert.equal(quietNow(at(23), q), true)
  const until = hoursEnd(at(23), q.to)
  assert.equal(until, at(7, 0, 11).getTime())
  assert.equal(quietNow(at(23, 30), q, until), false)
  assert.equal(quietNow(at(3, 0, 11), q, until), false)
  assert.equal(quietNow(at(23, 0, 11), q, until), true)
  // Pressed after midnight, it lasts to this morning, not tomorrow's.
  assert.equal(hoursEnd(at(2), q.to), at(7).getTime())
})

test('the compressor follows the volume and leaves quiet sound as it was', () => {
  const full = compressorFor(1), half = compressorFor(0.5)
  assert.equal(full.threshold, -24)
  assert.ok(Math.abs(half.threshold - -30.02) < 0.01)
  // The browser lifts by 10.8 dB at full volume; the trim takes exactly that back.
  assert.ok(Math.abs(20 * Math.log10(full.trim) + 10.8) < 1e-9)
  assert.ok(compressorFor(0).threshold >= -100)
})
