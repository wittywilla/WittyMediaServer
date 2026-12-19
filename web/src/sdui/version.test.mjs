// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { checkVersion, olderSide, VersionError } from './version.ts'

test('a document of this version is drawn; any other says which side to update', () => {
  assert.equal(olderSide({ version: 9 }), null)
  assert.equal(olderSide({ version: 10 }), 'app')
  assert.equal(olderSide({ version: 8 }), 'server')
  assert.equal(olderSide({}), 'server')
  assert.equal(olderSide(null), 'server')
  assert.equal(olderSide({ version: '9' }), 'server')
})

test('checkVersion throws a VersionError naming the older side', () => {
  assert.doesNotThrow(() => checkVersion({ version: 9 }))
  assert.throws(() => checkVersion({ version: 12 }), (e) => e instanceof VersionError && e.older === 'app')
})
