// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { plan, serverStream } from './routes.ts'

test('a play action with an address plays it in the app, with its title, muted when asked', () => {
  assert.deepEqual(plan({ type: 'play', url: '/api/v2/scenes/1/index.m3u8', params: { title: 'A scene', muted: true } }),
    { do: 'stream', url: '/api/v2/scenes/1/index.m3u8', title: 'A scene', muted: true })
  assert.deepEqual(plan({ type: 'play', url: '/api/v2/s.m3u8?t=1' }), { do: 'stream', url: '/api/v2/s.m3u8?t=1', muted: false })
  assert.deepEqual(plan({ type: 'play', url: '/api/v2/s.m3u8', params: { title: '  ', muted: 'yes' } }), { do: 'stream', url: '/api/v2/s.m3u8', muted: false })
})

test('a play names an item or an address, never both; an address that isn’t this server’s plays nothing', () => {
  assert.deepEqual(plan({ type: 'play', item: '3', url: '/api/v2/s.m3u8' }), { do: 'nothing' })
  assert.deepEqual(plan({ type: 'play' }), { do: 'nothing' })
  for (const url of ['https://elsewhere.example/s.m3u8', '//elsewhere.example/api/v2/s', '/api/v1/s.m3u8', '/web/s.m3u8',
    '/api/v2/../admin', '/api/v2/%2e%2e/admin', '/api/v2/a%2Fb', '/api/v2/a\\b', '/api/v2/a b', 'javascript:alert(1)', '/api/v2/' + 'x'.repeat(2048)]) {
    assert.deepEqual(plan({ type: 'play', url }), { do: 'nothing' }, url)
  }
})

test('serverStream keeps the path and query, and drops what follows #', () => {
  assert.equal(serverStream('/api/v2/a/b.m3u8?x=1#y'), '/api/v2/a/b.m3u8?x=1')
  assert.equal(serverStream('/api/v2/modules/m/live.m3u8'), '/api/v2/modules/m/live.m3u8')
  assert.equal(serverStream(7), null)
  assert.equal(serverStream('/api/v2/%zz'), null)
})
