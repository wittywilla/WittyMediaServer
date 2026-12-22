// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'
import { arranged, entriesOf } from './pageDoc.ts'

const doc = { id: 'home', title: 'Home', sections: [{ id: 'a' }, { id: 'b' }, { id: 'c' }] }

test('arranging reorders and removes, and keeps the rest of the document', () => {
  const next = arranged(doc, 'home', ['c', 'a', 'b'], new Set(['a']))
  assert.deepEqual(next, { id: 'home', title: 'Home', sections: [{ id: 'c' }, { id: 'b' }] })
  assert.equal(entriesOf(doc, 'home').length, 3, 'the one opened is untouched')
})
test('the menu’s entries are its items', () => {
  assert.deepEqual(entriesOf({ items: [{ id: 'x' }, null] }, 'menu'), [{ id: 'x' }])
})
