// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { nextChange, read, upAt } from './schedule.ts'

const s = (id, at, kind = 'lower-third') => ({ id, at, sec: 10, graphic: { kind, layers: [] } })

test('one of each kind is up, from its start to its end', () => {
  const list = [s('a', 100), s('b', 105), s('c', 105, 'corner')]
  assert.deepEqual(upAt(list, 99).map((x) => x.id), [])
  assert.deepEqual(upAt(list, 106).map((x) => x.id), ['a', 'c'])
  assert.deepEqual(upAt(list, 112).map((x) => x.id), ['b', 'c'])
})

test('the next change is the next start or end', () => {
  assert.equal(nextChange([s('a', 100)], 90), 10)
  assert.equal(nextChange([s('a', 100)], 105), 5)
  assert.equal(nextChange([s('a', 100)], 200), 60)
})

test('an answer of another shape is nothing', () => {
  assert.equal(read({ v: 2 }), null)
  assert.equal(read(null), null)
})
