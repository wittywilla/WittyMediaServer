// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { homeOnly, idsIn, linkOf, secretIn, sharePath } from './links.ts'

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

test('an address that only works at home', () => {
  for (const home of ['localhost', '127.0.0.1', '192.168.1.5', '10.0.0.2', '172.20.1.1', '100.100.1.1', '[::1]', '[fd00::2]', 'nas', 'nas.local', 'media.home.arpa']) assert.equal(homeOnly(home), true, home)
  for (const out of ['media.example.com', '8.8.8.8', '172.32.0.1', '[2001:db8::1]']) assert.equal(homeOnly(out), false, out)
})
