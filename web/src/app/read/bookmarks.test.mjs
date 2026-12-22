// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { deleteIfSure, markName, markOf, placeOf } from './bookmarkModel.ts'

test('a bookmark is deleted only after a yes', async () => {
  let gone = 0
  const remove = async () => { gone++ }
  assert.equal(await deleteIfSure(async () => false, remove), false)
  assert.equal(await deleteIfSure(async () => undefined, remove), false)
  assert.equal(await deleteIfSure(async () => { throw new Error('closed') }, remove), false)
  assert.equal(gone, 0)
  assert.equal(await deleteIfSure(async () => true, remove), true)
  assert.equal(gone, 1)
})

test('places and names', () => {
  assert.equal(markOf(2.5), 2500)
  assert.equal(placeOf(markOf(3.4071)), 3.407)
  assert.equal(markName('  ', 'Page 3'), 'Page 3')
  assert.equal(markName(' Dragon ', 'Page 3'), 'Dragon')
  assert.equal(markName('a'.repeat(300), '').length, 200)
})
