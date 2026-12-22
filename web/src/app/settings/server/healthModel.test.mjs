// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { fixBody } from './healthModel.ts'

const row = { key: 'missing:1', target: 'item', id: '1', members: [], fixes: ['forget', 'versions'] }

test('forgetting names the one title, and only when the row offers it', () => {
  assert.deepEqual(fixBody('forget', row), { action: 'forget', target: 'item', id: '1' })
  assert.equal(fixBody('forget', { ...row, fixes: ['scan'] }), null)
  assert.equal(fixBody('forget', { ...row, id: '' }), null)
  assert.equal(fixBody('forget', { ...row, target: 'library' }), null)
})

test('keeping as versions needs two copies or more', () => {
  assert.equal(fixBody('versions', row), null)
  assert.deepEqual(fixBody('versions', { ...row, members: [{ id: '1' }, { id: '2' }] }), { action: 'versions', ids: ['1', '2'] })
})
