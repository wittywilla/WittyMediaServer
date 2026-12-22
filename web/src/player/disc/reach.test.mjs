// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { moduleBase, openFailure } from './reach.ts'

test('a module id becomes its route prefix, and nothing else does', () => {
  assert.equal(moduleBase('wittydvd'), '/modules/wittydvd')
  assert.equal(moduleBase('witty-bluray2'), '/modules/witty-bluray2')
  for (const bad of ['', '../settings', 'WittyDVD', 'a/b', 'x?y', '-x']) assert.equal(moduleBase(bad), null, bad)
})

test('a missing module, a dead network and a silent one are told apart from the module’s own reasons', () => {
  assert.equal(openFailure({ name: 'Failed', code: 'unreachable', status: 0 }), 'unreachable')
  assert.equal(openFailure({ name: 'Failed', code: 'not_found', status: 404 }), 'unreachable')
  assert.equal(openFailure({ name: 'Failed', code: 'unknown', status: 502 }), 'unreachable')
  assert.equal(openFailure({ name: 'TimeoutError' }), 'timeout')
  // The module's own answers are shown as they are.
  assert.equal(openFailure({ name: 'Failed', code: 'DISC404', status: 404 }), 'said')
  assert.equal(openFailure({ name: 'Failed', code: 'DISC403', status: 403 }), 'said')
  assert.equal(openFailure(new Error('x')), 'said')
})
