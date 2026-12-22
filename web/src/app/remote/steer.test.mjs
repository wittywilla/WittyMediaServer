// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// node --experimental-strip-types --test web/src/app/remote/steer.test.mjs
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { stateOf, steer } from './steer.ts'

const media = () => ({ currentTime: 50, duration: 100, paused: false, volume: 0.5, muted: true, playbackRate: 1, readyState: 4, play() { this.paused = false; return Promise.resolve() }, pause() { this.paused = true } })

test('a player says how it is, and a place only when it has a length', () => {
  assert.deepEqual(stateOf(media(), 100, false), { status: 'playing', volume: 0.5, muted: true, rate: 1, positionSec: 50, durationSec: 100 })
  assert.equal(stateOf(media(), 100, true).status, 'buffering')
  assert.equal('positionSec' in stateOf(media(), 0, false), false)
  assert.equal(stateOf(null, 0, false).status, 'buffering')
})

test('commands act on the element, inside its limits', () => {
  const m = media()
  const go = (c) => steer(m, c, 100)
  go({ type: 'pause' }); assert.equal(m.paused, true)
  go({ type: 'resume' }); assert.equal(m.paused, false)
  go({ type: 'seek', bySec: 80 }); assert.equal(m.currentTime, 100)
  go({ type: 'volume', level: 3 }); assert.deepEqual([m.volume, m.muted], [1, false])
  go({ type: 'mute' }); assert.equal(m.muted, true)
  go({ type: 'mute', muted: false }); assert.equal(m.muted, false)
  go({ type: 'rate', rate: 9 }); assert.equal(m.playbackRate, 4)
  assert.equal(go({ type: 'audio', audio: '1' }), false, 'a track is the player’s to change')
})
