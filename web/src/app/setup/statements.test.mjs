// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { allTicked } from './statements.ts'

test('listings turn on only when every statement was read and ticked', () => {
  const words = { a: 'A', b: 'B' }
  assert.equal(allTicked(['a', 'b'], ['a', 'b'], words), true)
  assert.equal(allTicked(['a', 'b'], ['a'], words), false)
  assert.equal(allTicked([], [], words), false)
  assert.equal(allTicked(['a', 'new'], ['a', 'new'], words), false)
})
