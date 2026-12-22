// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { BURST, eventOf, makeQueue, pageOf, scrub, unquote, WINDOW_MS } from './rules.ts'

test('a page keeps its own names and nothing else', () => {
  assert.equal(pageOf('/settings/logs'), '/settings/logs')
  assert.equal(pageOf('/item/abc123?t=4'), '/item/:id')
  assert.equal(pageOf('/s/secretword'), '/s/:id')
  assert.equal(pageOf('/library/holidays'), '/library/:id')
})

test('addresses, tokens, e-mails and network addresses are taken out', () => {
  const said = scrub('GET https://my.host:9443/api/v2/items/9?token=abc failed for a@b.org at 10.0.0.4 with Bearer xyz.123')
  for (const bad of ['my.host', 'abc', 'a@b.org', '10.0.0.4', 'xyz.123', '/items/9']) assert.ok(!said.includes(bad), bad)
  assert.equal(scrub('at f (https://my.host/assets/index-Ab12.js:3:14)'), 'at f (/assets/index-Ab12.js:3:14)')
})

test('quoted words go, but not the name of what the code asked for', () => {
  assert.equal(unquote("Cannot read properties of undefined (reading 'name')"), "Cannot read properties of undefined (reading 'name')")
  assert.ok(!unquote('Unexpected token, "my secret words" is not valid JSON').includes('secret'))
  assert.ok(!eventOf({ kind: 'js', message: 'x', stack: 'Error: "typed"\n    at f (/assets/a.js:1:2)' }, '/', 0).stack.includes('typed'))
})

test('a burst sends a few and then a count', () => {
  const q = makeQueue()
  for (let i = 0; i < 40; i++) q.add(eventOf({ kind: 'js', message: `e${i}` }, '/', 0), 0)
  assert.equal(q.take(0).length, BURST)
  assert.equal(q.take(10).length, 0)
  assert.equal(q.due(10), WINDOW_MS)
  const [more] = q.take(WINDOW_MS)
  assert.equal(more.count, 40 - BURST)
  assert.equal(q.due(WINDOW_MS), undefined)
})

test('the same error again is counted, not sent twice', () => {
  const q = makeQueue()
  q.add(eventOf({ kind: 'js', message: 'boom' }, '/', 0), 0)
  q.add(eventOf({ kind: 'js', message: 'boom' }, '/', 1), 1)
  const sent = q.take(2)
  assert.equal(sent.length, 1)
  assert.equal(sent[0].count, 2)
})
