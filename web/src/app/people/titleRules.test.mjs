// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { namesAny, ruleOf, withRule } from './titleRules.ts'

test('a title is allowed or blocked, never both', () => {
  let x = { allowed: {}, blocked: {} }
  x = withRule(x, 'itemIds', '1', 'allowed')
  x = withRule(x, 'itemIds', '1', 'blocked')
  assert.equal(ruleOf(x, 'itemIds', '1'), 'blocked')
  assert.equal(namesAny(x.allowed), false)
  x = withRule(x, 'itemIds', '1', '')
  assert.equal(namesAny(x.blocked), false)
})

test('blocked wins when the server names one in both', () => {
  assert.equal(ruleOf({ allowed: { showIds: ['2'] }, blocked: { showIds: ['2'] } }, 'showIds', '2'), 'blocked')
})
