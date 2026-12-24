// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { midway } from './model.ts'

test('only a title left in the middle brings the player back', () => {
  assert.equal(midway(74_000, 299_000), true)
  assert.equal(midway(0, 299_000), false)
  assert.equal(midway(undefined, 299_000), false)
  assert.equal(midway(7_000, 7_000), false)
  assert.equal(midway(290_000, 299_000), false)
})
