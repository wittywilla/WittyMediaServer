// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import test from 'node:test'
import { near } from './longGridModel.ts'

const grid = { count: 1000, per: 20, gap: 10, top: 0, room: 400, heights: new Map([[0, 190]]), keep: [] }
const covers = (parts) => { let at = 0; for (const p of parts) { assert.equal(p.from, at); at = p.to } return at }

test('long grid: what is near the window is drawn, and the rest is one empty box of its height', () => {
  const parts = near(grid)
  assert.equal(covers(parts), 1000)
  assert.deepEqual(parts.map((p) => p.gap === undefined), [true, false])
  assert.equal(parts[0].to, 100) // five blocks of 200 reach past 2.25 windows
  assert.equal(parts[1].gap, 45 * 190 + 44 * 10)
})

test('long grid: scrolled to the middle, the whole height stays the same', () => {
  const parts = near({ ...grid, top: -5000 })
  assert.equal(covers(parts), 1000)
  assert.deepEqual(parts.map((p) => p.gap === undefined), [false, true, false])
  const drawn = (parts[1].to - parts[1].from) / 20
  assert.equal(parts[0].gap + 10 + drawn * 200 - 10 + 10 + parts[2].gap, 50 * 200 - 10)
})

test('long grid: the block focus is in stays, however far away', () => {
  const parts = near({ ...grid, top: -5000, keep: [0, -1] })
  assert.equal(covers(parts), 1000)
  assert.deepEqual(parts[0], { from: 0, to: 20 })
})

test('long grid: a short last block does not change what the others are taken to be', () => {
  const parts = near({ ...grid, count: 45, top: 5000, heights: new Map([[0, 190], [2, 60]]) })
  assert.deepEqual(parts, [{ from: 0, to: 45, gap: 190 + 10 + 190 + 10 + 60 }])
})
