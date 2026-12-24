// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import test from 'node:test'
import { hide } from './report.ts'

test('a report holds no address, name, ID or code', () => {
  const said = hide('At 203.0.113.7:443, [2001:db8::7] and relay.example.com, 12D3KooWQK1wnefoLrcVHbbnf5tLzbopUd3K3bFAoJpA7YJgL5pV, wittyrelay:3vQB7B6', ['relay.example.com'])
  for (const secret of ['203.0', '2001', 'relay.example', '12D3', '3vQB']) assert.ok(!said.includes(secret), said)
})

test('words and times stay', () => {
  assert.equal(hide('Tried at 12:30, 4 Mbit/s: fine'), 'Tried at 12:30, 4 Mbit/s: fine')
})
