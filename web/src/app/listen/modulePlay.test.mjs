// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { modulePlayPath, moduleStream, underApi } from './modulePlay.ts'

test('only a stream of this server, with its session, is played', () => {
  const url = '/api/v2/modules/made-up/stations/1/stream?ticket=t'
  const got = moduleStream({ type: 'play', url, params: { session: 'play-1', title: 'A station', live: true, queue: [{}, {}], start: 0 } })
  assert.equal(got.count, 2)
  assert.deepEqual(got.stream, { url, session: 'play-1', title: 'A station', live: true })
  for (const bad of [null, { type: 'back' }, { type: 'play', url, params: {} }, { type: 'play', url: 'https://elsewhere.example/x', params: { session: 's' } }, { type: 'play', url: '/api/v2/../x', params: { session: 's' } }]) assert.equal(moduleStream(bad), null)
  assert.equal(underApi('/api/v2/playbacks/play-1/now'), '/playbacks/play-1/now')
  assert.equal(underApi('/elsewhere'), '')
  assert.equal(modulePlayPath('made-up', { key: 'station/1?tag=a b' }), '/play-module/made-up?key=station%2F1%3Ftag%3Da+b')
})
