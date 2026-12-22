// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'
import { ownSessions } from './sessions.ts'

const all = [{ id: 'a', accountId: 'me' }, { id: 'b', accountId: 'child' }, { id: 'c', accountId: 'me' }, { id: 'd', accountId: '' }]

test('an administrator, who is told everyone’s devices, lists only their own', () => {
  assert.deepEqual(ownSessions(all, 'me').map((s) => s.id), ['a', 'c'])
})
test('with no account known nothing is listed, so nothing of anyone else’s can be signed out', () => {
  assert.deepEqual(ownSessions(all, ''), [])
  assert.deepEqual(ownSessions(all, 'stranger'), [])
})
