// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { draftOf, mayChange, mayCreate, ruleOf } from './model.ts'

test('only the owner or an administrator changes or deletes a collection, and Watch later is nobody’s', () => {
  const mine = { mine: true }, theirs = { mine: false }
  assert.equal(mayChange(mine, { role: 'adult' }), true)
  assert.equal(mayChange(theirs, { role: 'adult' }), false)
  assert.equal(mayChange(theirs, { role: 'admin' }), true)
  assert.equal(mayChange(mine, { role: 'kids' }), false)
  assert.equal(mayChange(mine, { role: 'guest' }), false)
  assert.equal(mayChange(mine, null), false)
  assert.equal(mayChange(null, { role: 'admin' }), false)
  assert.equal(mayChange({ mine: true, system: 'watchlater' }, { role: 'admin' }), false)
  assert.equal(mayCreate(undefined), false)
})

test('a rule keeps what the form doesn’t show, clamps numbers and leaves out what is empty', () => {
  const r = ruleOf({ ...draftOf(), genres: ' Comedy, ,Drama ', limit: '9999', ratingMin: '12' }, { libraries: [3], runtimeMaxSec: 60 })
  assert.deepEqual(r.genres, ['Comedy', 'Drama'])
  assert.equal(r.limit, 500)
  assert.equal(r.ratingMin, 10)
  assert.deepEqual(r.libraries, [3])
  assert.equal(r.runtimeMaxSec, 60)
  assert.equal('search' in r, false)
  assert.equal('yearFrom' in r, false)
})
