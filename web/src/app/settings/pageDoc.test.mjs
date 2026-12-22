// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'
import { arranged, entriesOf, newId, withSection } from './pageDoc.ts'

const doc = { id: 'home', title: 'Home', sections: [{ id: 'a' }, { id: 'b' }, { id: 'c' }] }

test('arranging reorders and removes, and keeps the rest of the document', () => {
  const next = arranged(doc, 'home', ['c', 'a', 'b'], new Set(['a']))
  assert.deepEqual(next, { id: 'home', title: 'Home', sections: [{ id: 'c' }, { id: 'b' }] })
  assert.equal(entriesOf(doc, 'home').length, 3, 'the one opened is untouched')
})
test('the menu’s entries are its items', () => {
  assert.deepEqual(entriesOf({ items: [{ id: 'x' }, null] }, 'menu'), [{ id: 'x' }])
})

test('a new section’s name is free, and a section takes the place of its own name', () => {
  const doc = { sections: [{ id: 'shelf' }, { id: 'tabs', children: [{ id: 'shelf-2' }] }] }
  assert.equal(newId(doc, 'Shelf'), 'shelf-3')
  assert.equal(withSection(doc, { id: 'shelf', locked: true }).sections.length, 2)
  assert.equal(withSection(doc, { id: 'hero' }).sections.length, 3)
})
