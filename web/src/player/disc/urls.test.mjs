// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The addresses of a disc module's routes, as the contract says them.
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { actionPath, artUrl, bdjFrameUrl, bdjPath, openPath, sessionPath, soundOf, soundUrl, streamUrl, subpicUrl, subsPath } from './urls.ts'

const base = '/modules/wittydvd'

test('calls through Http have no /api/v2: it puts that in front itself', () => {
  assert.equal(openPath(base, 'abc'), '/modules/wittydvd/discs/abc/sessions')
  assert.equal(sessionPath(base, 's1'), '/modules/wittydvd/sessions/s1')
  assert.equal(actionPath(base, 's1'), '/modules/wittydvd/sessions/s1/action')
  assert.equal(bdjPath(base, 's1', -1), '/modules/wittydvd/sessions/s1/bdj?since=-1')
  assert.equal(subsPath(base, 's1', 2, 3, 0, 120), '/modules/wittydvd/sessions/s1/subs?ttn=2&stream=3&from=0&to=120')
})

test('what the browser fetches has /api/v2 in front', () => {
  assert.equal(artUrl(base, 's1', 4, 'overlay', 0), '/api/v2/modules/wittydvd/sessions/s1/art/4/overlay/0?f=0')
  assert.equal(artUrl(base, 's1', 4, 'highlight', 7, 3), '/api/v2/modules/wittydvd/sessions/s1/art/4/highlight/7?f=3')
  assert.equal(artUrl(base, 's1', 4, 'effect', 2), '/api/v2/modules/wittydvd/sessions/s1/art/4/effect/2?f=0')
  assert.equal(soundUrl(base, 's1', 5), '/api/v2/modules/wittydvd/sessions/s1/sound/5')
  assert.equal(subpicUrl(base, 's1', 'k 1'), '/api/v2/modules/wittydvd/sessions/s1/subpic/k%201')
  assert.equal(bdjFrameUrl(base, 's1', 9), '/api/v2/modules/wittydvd/sessions/s1/bdj/frame?c=9')
})

test('a menu\'s sound numbers count from 1, the server\'s from 0', () => {
  assert.equal(soundOf(1), 0)
  assert.equal(soundOf(3), 2)
})

test('the stream\'s address is made whole whichever way the server names it', () => {
  assert.equal(streamUrl(base, '/api/v2/modules/wittydvd/hls/x/index.m3u8'), '/api/v2/modules/wittydvd/hls/x/index.m3u8')
  assert.equal(streamUrl(base, '/modules/wittydvd/hls/x/index.m3u8'), '/api/v2/modules/wittydvd/hls/x/index.m3u8')
  assert.equal(streamUrl(base, 'hls/x/index.m3u8'), '/api/v2/modules/wittydvd/hls/x/index.m3u8')
  assert.equal(streamUrl(base, 'https://media.example/x.m3u8'), 'https://media.example/x.m3u8')
})
