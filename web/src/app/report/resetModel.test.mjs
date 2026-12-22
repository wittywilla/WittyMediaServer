// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { mayReset } from './resetModel.ts'

test('a reset needs the word, and nothing in the way', () => {
  assert.equal(mayReset({}, 'RESET'), true)
  assert.equal(mayReset({}, 'reset'), false)
  assert.equal(mayReset({}, ''), false)
  assert.equal(mayReset({ blocked: 'a backup runs' }, 'RESET'), false)
  assert.equal(mayReset({ pending: {} }, 'RESET'), false)
})
