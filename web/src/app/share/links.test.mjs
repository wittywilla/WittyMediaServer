// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { idsIn, linkOf, secretIn, sharePath } from './links.ts'

test('a link and the secret in it', () => {
  assert.equal(linkOf('http://home:1234', 'aB-_9'), 'http://home:1234/s/aB-_9')
  assert.equal(secretIn('/s/aB-_9'), 'aB-_9')
  assert.equal(secretIn('/s/aB-_9/'), 'aB-_9')
  for (const other of ['/', '/s', '/s/', '/s/a/b', '/settings', '/x/s/a', '/s/%E0%A4%A']) assert.equal(secretIn(other), null, other)
})

test('what is shared, in an address', () => {
  assert.equal(sharePath(['12']), '/share/12')
  assert.equal(sharePath(['12', '13'], 'Summer & sea'), '/share/12,13?title=Summer+%26+sea')
  assert.deepEqual(idsIn('12,13,12, 14'), ['12', '13', '14'])
  assert.deepEqual(idsIn('12,../x,,-1'), ['12'])
  assert.deepEqual(idsIn(undefined), [])
})
