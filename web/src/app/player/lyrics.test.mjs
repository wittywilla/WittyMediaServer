// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { lineAt, NUDGE_MS, nudged, placeOf, unsettled } from './lyrics.ts'

const lines = [1000, 4000, 4000, 9000].map((atMs) => ({ atMs, text: 'la', words: [] }))

test('the line being sung is the last one that has started', () => {
  assert.deepEqual([0, 999, 1000, 3999, 4000, 8999, 9000, 1e9].map((ms) => lineAt(lines, ms)), [-1, -1, 0, 0, 2, 2, 3, 3])
  assert.equal(lineAt([], 5000), -1)
})

test('a press moves the words a quarter of a second, and never further than two minutes from where they start', () => {
  assert.equal(nudged(0, 0, NUDGE_MS), 250)
  assert.equal(nudged(12_000, 12_000, -NUDGE_MS), 11_750)
  assert.equal(nudged(120_000, 0, NUDGE_MS), 120_000)
  assert.equal(nudged(-108_000, 12_000, -NUDGE_MS), -108_000)
})

test('a line goes to where it is sung in the video, and never before its start', () => {
  assert.equal(placeOf(lines[1], 12_500), 16.5)
  assert.equal(placeOf(lines[0], -5000), 0)
})

test('lyrics still being worked out are asked for again', () => {
  assert.equal(unsettled({ retry: true, timing: 'none' }), true)
  assert.equal(unsettled({ retry: false, timing: 'working' }), true)
  assert.equal(unsettled({ retry: false, timing: 'set' }), false)
})
