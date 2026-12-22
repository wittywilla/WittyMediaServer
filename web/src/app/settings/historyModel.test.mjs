// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { mayForgetOwn, mayReadTheirs, withPage } from './historyModel.ts'

const who = (id, role) => ({ id, role })

test('only a grown up forgets their own history', () => {
  assert.equal(mayForgetOwn('admin'), true)
  assert.equal(mayForgetOwn('adult'), true)
  for (const role of ['kids', 'guest', 'something new']) assert.equal(mayForgetOwn(role), false)
})

test('another history is a kids or guest profile, looked after', () => {
  assert.equal(mayReadTheirs(who('1', 'admin'), who('2', 'kids')), true)
  assert.equal(mayReadTheirs(who('1', 'admin'), who('2', 'guest')), true)
  assert.equal(mayReadTheirs(who('1', 'adult'), who('2', 'kids')), true)
  assert.equal(mayReadTheirs(who('1', 'adult'), who('2', 'guest')), false)
  assert.equal(mayReadTheirs(who('1', 'admin'), who('2', 'adult')), false)
  assert.equal(mayReadTheirs(who('1', 'kids'), who('2', 'kids')), false)
  assert.equal(mayReadTheirs(who('1', 'admin'), who('1', 'kids')), false)
})

test('a page adds only what is not listed yet', () => {
  const a = { day: '2026-01-02', itemId: '1' }, b = { day: '2026-01-01', itemId: '1' }
  assert.deepEqual(withPage([a], [a, b]), [a, b])
})
