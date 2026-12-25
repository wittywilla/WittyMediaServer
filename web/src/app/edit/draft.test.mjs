// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { draftKey, dropDraft, readDraft, writeDraft } from './draft.ts'

const store = () => { const m = new Map(); return { getItem: (k) => m.get(k) ?? null, setItem: (k, v) => m.set(k, v), removeItem: (k) => m.delete(k) } }

test('a draft comes back until it is dropped or a month old', () => {
  const s = store(), key = draftKey('2', 'lyrics.14')
  assert.equal(writeDraft(s, key, { a: 1 }, 1000), true)
  assert.deepEqual(readDraft(s, key, 2000), { at: 1000, value: { a: 1 } })
  assert.equal(readDraft(s, draftKey('3', 'lyrics.14'), 2000), null)
  assert.equal(readDraft(s, key, 1000 + 31 * 86_400_000), null)
  assert.equal(s.getItem(key), null)
  writeDraft(s, key, 1, 0); dropDraft(s, key)
  assert.equal(readDraft(s, key, 1), null)
})

test('a device that keeps nothing says so', () => {
  const full = { getItem: () => '{', setItem: () => { throw new Error('full') }, removeItem: () => {} }
  assert.equal(writeDraft(full, 'k', 1, 0), false)
  assert.equal(readDraft(full, 'k', 0), null)
})
