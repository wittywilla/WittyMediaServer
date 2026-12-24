// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import test from 'node:test'
import { atLiveEdge, listWindow, seekableWindow } from './live.ts'

const list = { edge: 100, targetduration: 2, fragments: [{ start: 40 }] }

test('the window runs from the oldest piece to the live point, never past the newest', () => {
  assert.deepEqual(listWindow(list, 94), { start: 40, edge: 94, slack: 6 })
  assert.equal(listWindow(list, null).edge, 94)
  assert.equal(listWindow(list, 500).edge, 100)
  assert.equal(listWindow({ ...list, fragments: [] }, 94), null)
  assert.equal(seekableWindow({ length: 0, start: () => 0, end: () => 0 }), null)
  assert.deepEqual(seekableWindow({ length: 1, start: () => 10, end: () => 70 }), { start: 10, edge: 64, slack: 12 })
})

test('paused or far behind is not live', () => {
  const w = listWindow(list, 94)
  assert.equal(atLiveEdge(w, 93, false), true)
  assert.equal(atLiveEdge(w, 93, true), false)
  assert.equal(atLiveEdge(w, 60, false), false)
})
