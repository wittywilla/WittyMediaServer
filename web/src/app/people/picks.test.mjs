// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { isPicked, offered, picked } from './picks.ts'

test('a chosen name stays on offer when the libraries no longer have it', () => {
  assert.deepEqual(offered(['Drama'], ['Horror']), ['Drama', 'Horror'])
  assert.deepEqual(offered(['Drama'], ['drama', ' ']), ['Drama'])
  assert.deepEqual(offered([], ['Horror']), ['Horror'])
})

test('ticking and unticking, whatever the case', () => {
  assert.equal(isPicked(['Horror'], 'horror'), true)
  assert.deepEqual(picked(['Horror'], 'HORROR', false), [])
  assert.deepEqual(picked(['Horror'], 'horror', true), ['horror'])
  assert.deepEqual(picked(['Horror'], 'War', true), ['Horror', 'War'])
  assert.deepEqual(picked(['Horror'], '  ', true), ['Horror'])
})
