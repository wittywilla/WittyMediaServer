// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { changesOf, draftOf, formOf } from './schema.ts'

const page = {
  pages: [{ id: 'main', title: 'Main' }, { id: 'play', title: 'Playing' }],
  schema: { properties: {
    folder: { type: 'string', title: 'Folder' },
    key: { type: 'string', 'x-witty-secret': true },
    speed: { type: 'number', 'x-witty-page': 'play' },
    who: { type: 'string', oneOf: [{ const: 'all', title: 'Everyone' }] },
    odd: { type: 'object' },
  } },
}

test('settings are drawn on their pages, and shapes a form can’t hold are left out', () => {
  const form = formOf(page)
  assert.deepEqual(form.map((p) => [p.id, p.groups[0].rows.map((r) => r.control)]), [['main', ['text', 'secret', 'choice']], ['play', ['number']]])
})

test('a choice without a name is told in words', () => {
  const [{ groups: [{ rows: [row] }] }] = formOf({ schema: { properties: { fit: { type: 'string', enum: ['', 'auto', 'wholePage', 'two-up', 'KeyO'] } } } })
  assert.deepEqual(row.options.map((o) => o.label), ['', 'Auto', 'Whole page', 'Two up', 'Key O'])
})

test('only what changed is sent, and a secret is taken away only when asked', () => {
  const form = formOf(page)
  const was = draftOf(form, { folder: '/a', speed: 2, who: 'all' })
  assert.deepEqual(changesOf(form, was, was), {})
  assert.deepEqual(changesOf(form, was, { ...was, speed: '', folder: '/b' }), { folder: '/b', speed: null })
  assert.deepEqual(changesOf(form, was, was, ['key']), { key: null })
})
