// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { clock, isHls, playedElsewhere, playFromSearch, playPath, progressOf, soundOnly, streamFromSearch, streamPath, streamPlayback, streamRoute, titleLength } from './media.ts'

test('HLS is told by its type', () => {
  assert.equal(isHls({ mimeType: 'application/vnd.apple.mpegurl' }), true)
  assert.equal(isHls({ mimeType: 'video/mp4' }), false)
})

test('music plays with no picture; films and episodes with one', () => {
  assert.equal(soundOnly('track'), true)
  assert.equal(soundOnly('movie'), false)
  assert.equal(soundOnly('episode'), false)
  assert.equal(soundOnly(undefined), false)
})

test('a place is kept in milliseconds, and the end (last minute or 95%) counts as watched', () => {
  assert.deepEqual(progressOf(61.4, 3600), { positionMs: 61400 })
  assert.deepEqual(progressOf(3550, 3600), { positionMs: 3550000, watched: true })
  assert.deepEqual(progressOf(95, 100), { positionMs: 95000, watched: true })
  assert.deepEqual(progressOf(10, NaN), { positionMs: 10000 })
})

test('times read as m:ss or h:mm:ss', () => {
  assert.equal(clock(0), '0:00')
  assert.equal(clock(65), '1:05')
  assert.equal(clock(3725), '1:02:05')
  assert.equal(clock(NaN), '0:00')
})

test('a play action opens the title in the app, from the start when it says so', () => {
  assert.equal(playPath('42'), '/play/42')
  assert.equal(playPath('42', { resume: true }), '/play/42')
  assert.equal(playPath('a/b', { resume: false }), '/play/a%2Fb?from=start')
  assert.equal(playPath('42', { at: 0 }), '/play/42?from=start')
})

test('a play can start at a time, and in the corner', () => {
  assert.equal(playPath('42', { at: 90.5 }), '/play/42?at=90.5')
  assert.equal(playPath('42', { at: 12 }, true), '/play/42?at=12&mini=1')
  assert.equal(playPath('42', {}, true), '/play/42?mini=1')
  assert.equal(playPath('42', { at: -3 }), '/play/42', 'a time before the start is no time')
  assert.deepEqual(playFromSearch(''), { atMs: undefined, mini: false })
  assert.deepEqual(playFromSearch('?from=start'), { atMs: 0, mini: false })
  assert.deepEqual(playFromSearch('?at=90.5&mini=1'), { atMs: 90500, mini: true })
  assert.deepEqual(playFromSearch('?at=nope'), { atMs: undefined, mini: false })
  assert.deepEqual(playFromSearch(new URL('http://x' + playPath('7', { at: 3.25 }, true)).search), { atMs: 3250, mini: true })
})

test('a stream has a page of its own, with its title, muted and the corner in the address', () => {
  const url = '/api/v2/scenes/1/index.m3u8?t=2'
  assert.equal(streamRoute(url), '/stream/%2Fapi%2Fv2%2Fscenes%2F1%2Findex.m3u8%3Ft%3D2')
  const path = streamPath(url, { title: 'A scene', muted: true }, true)
  assert.ok(path.startsWith(streamRoute(url) + '?'))
  assert.deepEqual(streamFromSearch(path.slice(path.indexOf('?'))), { title: 'A scene', muted: true, mini: true })
  assert.deepEqual(streamFromSearch(''), { muted: false, mini: false })
  assert.equal(decodeURIComponent(streamRoute(url).slice('/stream/'.length)), url)
})

test('a stream plays as it is: HLS when its address says so, no session, place or tracks', () => {
  const p = streamPlayback('/api/v2/s/index.m3u8?t=1')
  assert.ok(isHls(p))
  assert.deepEqual([p.id, p.positionMs, p.audioTracks.length, p.subtitleTracks.length], ['', 0, 0, 0])
  assert.equal(isHls(streamPlayback('/api/v2/s/clip.mp4')), false)
})

test('a disc is played by its module’s page; a route beside an address is only information', () => {
  assert.equal(playedElsewhere({ url: '', route: '/play/disc/wittydvd/7' }), '/play/disc/wittydvd/7')
  assert.equal(playedElsewhere({ url: '', route: '/play/disc/wittydvd/7?start=menu' }), '/play/disc/wittydvd/7?start=menu')
  assert.equal(playedElsewhere({ url: '/api/v2/stream/x', route: '/play/disc/wittydvd/7' }), undefined)
  assert.equal(playedElsewhere({ url: '/api/v2/stream/x' }), undefined)
  for (const route of ['/api/modules/wittydvd/discs/7/play', '//elsewhere.example/play/disc/a/b', '/play/disc/../x/y', 'https://elsewhere.example', '/play/disc/a']) {
    assert.equal(playedElsewhere({ url: '', route }), null, route)
  }
})

test('a disc resumes where the person got to, unless its page names a title or there is no place', () => {
  const at = (route, positionMs) => playedElsewhere({ url: '', route, positionMs })
  assert.equal(at('/play/disc/wittydvd/1', 90_500), '/play/disc/wittydvd/1?t=90')
  assert.equal(at('/play/disc/wittydvd/1?mode=menu', 90_000), '/play/disc/wittydvd/1?mode=menu&t=90')
  assert.equal(at('/play/disc/wittydvd/1?mode=menu', 0), '/play/disc/wittydvd/1?mode=menu')
  assert.equal(at('/play/disc/wittydvd/1?ttn=3', 90_000), '/play/disc/wittydvd/1?ttn=3')
})

test('the length of a title: the runtime while the list grows, the element\'s own once it is whole', () => {
  assert.equal(titleLength(Infinity, 1417000, false), 1417)
  assert.equal(titleLength(NaN, 1417000, false), 1417)
  assert.equal(titleLength(12, 1417000, false), 1417)
  assert.equal(titleLength(1415, 1417000, false), 1415)
  assert.equal(titleLength(1300, 1417000, true), 1300)
  assert.equal(titleLength(90, undefined, false), 90)
  assert.equal(titleLength(Infinity, undefined, false), 0)
  assert.deepEqual(progressOf(1400, titleLength(Infinity, 1417000, false)), { positionMs: 1400000, watched: true })
})
