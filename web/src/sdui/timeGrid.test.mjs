// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { focusMap, next, timeAt } from './focus.ts'
import { slotLabel } from './model.ts'
import { gone, isOn, place, samePage, shiftAction, shiftTo, windowOf } from './timeGrid.ts'

const H = 3600
const w = { start: 100 * H, end: 102 * H }

test('a slot stands where its times are in the window, cut at the edges', () => {
  assert.deepEqual(windowOf({ start: 5, end: 5 }), null)
  assert.deepEqual(windowOf(w), w)
  assert.deepEqual(place({ start: 99 * H, end: 101 * H }, w), { at: 0, wide: 0.5 })
  assert.deepEqual(place({ start: 101 * H, end: 105 * H }, w), { at: 0.5, wide: 0.5 })
  assert.equal(place({ start: 90 * H, end: 100 * H }, w), null)
})

test('on now, and how much has gone by; a gap is never on', () => {
  const p = { start: 100 * H, end: 104 * H }
  assert.equal(isOn(p, 101 * H), true)
  assert.equal(isOn(p, 104 * H), false)
  assert.equal(isOn({ ...p, kind: 'gap' }, 101 * H), false)
  assert.equal(gone(p, 101 * H), 0.25)
  assert.equal(gone({ start: 5, end: 5 }, 5), 0)
})

test('a slot is read as its title, what follows, its times, its marks, and that it is on; an unknown mark is left out', () => {
  assert.equal(slotLabel({ title: 'Quiet Orchard', subtitle: 'Part 2', time: '19:15 to 21:15', flags: ['encrypted', 'premiere'] }, true), 'Quiet Orchard, Part 2, 19:15 to 21:15, Encrypted, On now')
  assert.equal(slotLabel({ title: '', time: '19:30 to 20:30', kind: 'gap' }, false), '19:30 to 20:30')
})

test('past an edge the window moves by half of itself, on half hours, and the action says where to', () => {
  assert.equal(shiftTo(w, 'later'), 101 * H)
  assert.equal(shiftTo(w, 'earlier'), 99 * H)
  assert.equal(shiftTo({ start: 0, end: 5400 }, 'later'), 3600)
  assert.equal(shiftTo({ start: 0, end: 900 }, 'later'), 1800)
  assert.deepEqual(shiftAction({ type: 'navigate', to: '/page/guide?group=2&at=1' }, 7200), { type: 'navigate', to: '/page/guide?group=2&at=7200' })
  assert.deepEqual(shiftAction({ type: 'command', op: 'madeup:shift', params: { a: 1 } }, 'now'), { type: 'command', op: 'madeup:shift', params: { a: 1, at: 'now' } })
  assert.equal(samePage({ type: 'navigate', to: '/page/guide?group=2' }, '/page/guide'), true)
  assert.equal(samePage({ type: 'navigate', to: '/page/other' }, '/page/guide'), false)
})

// Three rows: a, in halves; b, one long slot; c, in halves. A card stands above and below.
const slot = (id, start, end) => ({ type: 'TimeSlot', id, props: { start: start * H, end: end * H }, focus: { order: 1, group: 'guide' } })
const root = { type: 'Page', id: 'page', children: [
  { type: 'Button', id: 'top', focus: { order: 0 } },
  { type: 'TimeGrid', id: 'guide', props: w, children: [
    { type: 'TimeRow', id: 'a', children: [slot('a1', 99, 101), slot('a2', 101, 103)] },
    { type: 'TimeRow', id: 'b', children: [slot('b1', 98, 104)] },
    { type: 'TimeRow', id: 'none', children: [] },
    { type: 'TimeRow', id: 'c', children: [slot('c1', 100, 101), slot('c2', 101, 102)] },
  ] },
  { type: 'Button', id: 'end', focus: { order: 9 } },
] }

test('left and right move along a schedule’s row and stop at its ends; up and down go row by row and out of it', () => {
  const map = focusMap(root)
  assert.equal(next(map, 'a1', 'right'), 'a2')
  assert.equal(next(map, 'a2', 'right'), null, 'never on into the next row')
  assert.equal(next(map, 'b1', 'left'), null)
  assert.equal(next(map, 'a1', 'up'), 'top')
  assert.equal(next(map, 'c2', 'down'), 'end')
  assert.equal(next(map, 'a1', 'down'), 'b1')
  assert.equal(next(map, 'end', 'up', { guide: 'c1' }), 'c1')
})

test('up and down keep to the same time, also across a long slot that began earlier', () => {
  const map = focusMap(root), left = {}
  const guide = map.stops[map.stopOf.a1]
  const down = (from) => { const to = next(map, from, 'down', left); left['guide@'] = String(timeAt(guide, from, left)); return to }
  assert.equal(down('a2'), 'b1')
  assert.equal(down('b1'), 'c2', 'the time it came down at, not where the long slot starts')
  // From a slot that doesn't hold the kept time, its own start in view counts.
  assert.equal(timeAt(guide, 'c1', left), 100 * H)
  assert.equal(timeAt(guide, 'a1', {}), 100 * H, 'where it starts in view, not before the window')
})
