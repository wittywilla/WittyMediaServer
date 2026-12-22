// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'
import { frameDocument, setFrameDocument, watchFrameDocument } from './pageDocument.ts'

const dock = { type: 'Dock', id: 'dock', children: [{ type: 'Button', id: 'b' }] }
const doc = { version: 9, page: { id: 'home' }, layout: {}, regions: { statusBar: [{ text: 'hello' }], systemDock: [{ id: 'a', label: 'find', route: '/search' }] }, root: { type: 'Page', id: 'p', children: [dock] } }

test('the frame has no document until a page says one, and none after it goes', () => {
  assert.equal(frameDocument(), '')
  setFrameDocument(doc)
  assert.deepEqual(JSON.parse(frameDocument()), doc)
  setFrameDocument(undefined)
  assert.equal(frameDocument(), '')
})

test('it is told again only when a part the frame reads changes', () => {
  setFrameDocument(undefined)
  let told = 0
  const stop = watchFrameDocument(() => { told++ })
  setFrameDocument(doc)
  setFrameDocument(doc)
  // More cards under the same dock, regions and layout.
  setFrameDocument({ ...doc, root: { ...doc.root, children: [{ type: 'Grid', id: 'g' }, dock] } })
  assert.equal(told, 1)
  setFrameDocument({ ...doc, root: { ...doc.root, children: [] } })
  assert.equal(told, 2)
  stop()
  setFrameDocument(undefined)
  assert.equal(told, 2)
})

test('the words the frame draws are the person\'s', () => {
  setFrameDocument(undefined)
  setFrameDocument(doc, (s) => s.toUpperCase())
  const got = JSON.parse(frameDocument())
  assert.equal(got.regions.statusBar[0].text, 'HELLO')
  assert.equal(got.regions.systemDock[0].label, 'FIND')
  assert.equal(doc.regions.statusBar[0].text, 'hello')
  setFrameDocument(undefined)
})
