// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// node --experimental-strip-types --test web/src/app/remote/rules.test.mjs
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { controls, eventReader, mediaKind, placeNow, plays, seekTo, stepIn, takes, withEvent } from './rules.ts'

const device = (over = {}) => ({ id: 'a', online: true, state: { status: 'playing', durationSec: 100, volume: 0.5 }, capabilities: { mediaKinds: ['video'], features: ['seek', 'volume', 'navigate'] }, ...over })

test('a title’s kind is said in the remote’s words', () => {
  assert.deepEqual(['movie', 'episode', 'extra', 'track', 'photo', 'comic', undefined].map(mediaKind), ['video', 'video', 'video', 'audio', 'photo', 'book', 'video'])
})

test('music has no picture tracks to change, and a disc has', () => {
  assert.equal(takes('audio', 'subtitle'), false)
  assert.equal(takes('disc', 'subtitle'), true)
})

test('only what a device can do now is offered', () => {
  const c = controls(device())
  assert.equal(c.rate, false)
  assert.deepEqual([c.play, c.seek, c.step, c.volume, c.audio, c.subtitles, c.keys], [true, true, false, true, false, false, true])
  assert.equal(controls(device({ state: { status: 'idle' } })).play, false)
  assert.equal(controls(device({ hidden: true })).seek, false)
  assert.ok(Object.values(controls(device({ online: false }))).every((x) => x === false))
  assert.equal(plays(device(), 'audio'), false)
  assert.equal(plays(device({ online: false }), 'video'), false)
})

test('a playing device moves on at its speed, never past the end, and a paused one stands still', () => {
  assert.equal(placeNow({ status: 'playing', positionSec: 10, rate: 2, durationSec: 100 }, 1000, 6000), 20)
  assert.equal(placeNow({ status: 'playing', positionSec: 99, durationSec: 100 }, 1000, 60000), 100)
  assert.equal(placeNow({ status: 'paused', positionSec: 10 }, 1000, 6000), 10)
  assert.equal(placeNow({ status: 'playing', positionSec: 10 }, 6000, 1000), 10)
})

test('a seek stays inside what plays', () => {
  assert.equal(seekTo({ bySec: -30 }, 10, 100), 0)
  assert.equal(seekTo({ positionSec: 500 }, 10, 100), 100)
  assert.equal(seekTo({ bySec: 10 }, 10, 0), 20)
})

test('a queue ends at both ends', () => {
  assert.deepEqual([stepIn(['a', 'b'], 0, 1), stepIn(['a', 'b'], 1, 1), stepIn(['a', 'b'], 0, -1)], [1, null, null])
})

test('events are read however the stream is cut, and comments are passed over', () => {
  const got = []
  const read = eventReader((event, data) => got.push([event, data]))
  for (const c of ':\n\nevent: hello\r\ndata: {"v":1}\r\n\r\nevent: command\ndata: {"type":\ndata: "stop"}\n\nevent: broken\ndata: {\n\n') read(c)
  assert.deepEqual(got, [['hello', { v: 1 }], ['command', { type: 'stop' }]])
})

test('the list follows the stream', () => {
  let l = withEvent(null, 'snapshot', { devices: [{ id: 'a' }] })
  l = withEvent(l, 'device', { device: { id: 'b' } })
  l = withEvent(l, 'device', { device: { id: 'a', name: 'TV' } })
  assert.deepEqual(l, [{ id: 'a', name: 'TV' }, { id: 'b' }])
  assert.deepEqual(withEvent(l, 'gone', { id: 'a' }), [{ id: 'b' }])
})
