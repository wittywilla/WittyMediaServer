// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { cutTo, furthest, moved, scrolledTo } from './scrolls.ts'

const menu = { node: 'frame.nav', rect: { x: 0, y: 100, w: 80, h: 300 }, content: 500, down: true }
const row = (n) => ({ x: 10, y: 100 + n * 50, w: 60, h: 50 })

test('a menu scrolls as far as its last entry and no further', () => {
  assert.equal(furthest(menu), 200)
  assert.equal(furthest({ ...menu, content: 200 }), 0)
  assert.equal(scrolledTo(menu, row(9), 0), 200)
  assert.equal(scrolledTo(menu, row(0), 200), 0)
})

test('an entry in sight moves nothing, and one out of sight comes in with half of its neighbour', () => {
  assert.equal(scrolledTo(menu, row(2), 0), 0)
  assert.equal(scrolledTo(menu, row(6), 0), 75)
})

test('what is scrolled out of sight is cut off where the room ends', () => {
  assert.equal(cutTo(menu.rect, row(1)), undefined)
  assert.equal(cutTo(menu.rect, { ...row(5), y: 380 }), 'inset(0px 0px 30px 0px)')
})

test('a row read from the right moves right', () => {
  const along = { node: 'n', rect: { x: 0, y: 0, w: 300, h: 40 }, content: 600, from_right: true }
  assert.deepEqual(moved(along, 50), [50, 0])
  assert.equal(scrolledTo(along, { x: -200, y: 0, w: 100, h: 40 }, 0), 250)
})
