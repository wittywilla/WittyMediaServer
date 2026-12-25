// SPDX-License-Identifier: AGPL-3.0-or-later
import test from 'node:test'
import assert from 'node:assert/strict'
import { addTurn, pageAt } from './readAloudModel.ts'

test('the page at a time is the last turn at or before it', () => {
  const turns = [{ atMs: 0, positionMs: 0 }, { atMs: 5000, positionMs: 1000 }]
  assert.equal(pageAt(turns, 4999), 0)
  assert.equal(pageAt(turns, 5000), 1000)
  assert.equal(pageAt([], 10), undefined)
})

test('pages flipped past are one turn, and the first stays', () => {
  let turns = addTurn([], 0, 0)
  turns = addTurn(turns, 500, 1000)
  assert.equal(turns.length, 2)
  turns = addTurn(turns, 900, 2000)
  assert.deepEqual(turns[1], { atMs: 500, positionMs: 2000 })
  assert.equal(addTurn(turns, 9000, 2000), turns)
})
