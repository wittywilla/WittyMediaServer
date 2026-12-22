// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { inputOf, linesOf, moved, newLine } from './castModel.ts'

const credit = (name, role) => ({ personId: name, name, role, hasPhoto: false, character: 'c', job: 'j' })

test('the whole list is sent, so whoever stays keeps their id and nobody is dropped by moving', () => {
  const lines = linesOf([credit('b', 'crew'), credit('a', 'cast'), credit('c', 'guest')])
  assert.deepEqual(lines.map((l) => l.name), ['a', 'c', 'b'])
  assert.deepEqual(moved(lines, 1, 1), lines, 'the cast is not moved among the crew')
  assert.deepEqual(inputOf(moved(lines, 1, -1)), [
    { personId: 'c', name: 'c', role: 'guest', character: 'c' },
    { personId: 'a', name: 'a', role: 'cast', character: 'c' },
    { personId: 'b', name: 'b', role: 'crew', job: 'j' },
  ])
  assert.equal(newLine(lines, 'cast').length, 4)
})
