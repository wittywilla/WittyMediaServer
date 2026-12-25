// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'
import { beganAgain, expired, firstPick, goOn, percent, placeToSend, playable, room } from './model.ts'

test('a copy is played until its end and not after, nor without one', () => {
  const now = Date.parse('2026-12-25T00:00:00Z')
  assert.equal(playable({ state: 'ready', endsAt: '2026-12-26T00:00:00Z' }, now), true)
  assert.equal(playable({ state: 'getting', endsAt: '2026-12-26T00:00:00Z' }, now), false)
  assert.equal(expired({ endsAt: '2026-12-25T00:00:00Z' }, now), true)
  assert.equal(expired({}, now), true)
  assert.equal(expired({ endsAt: 'soon' }, now), true)
})

test('what is still on its way takes its room', () => {
  assert.equal(room({}, []), null)
  const at = (all) => room({ quota: 2e9, usage: 5e8 }, all)
  assert.equal(at([]), 14e8)
  assert.equal(at([{ state: 'getting', bytes: 6e8, got: 1e8 }, { state: 'ready', bytes: 4e8, got: 4e8 }]), 9e8)
  assert.equal(at([{ state: 'waiting', bytes: 9e9, got: 0 }]), 0)
})

test('the size offered first is 720p, or what fits', () => {
  const sizes = [['original', 3e9], ['1080p', 6e8], ['720p', 3e8], ['480p', 1e8]].map(([quality, bytes]) => ({ quality, bytes, ready: false }))
  assert.equal(firstPick(sizes, null).quality, '720p')
  assert.equal(firstPick(sizes, 2e8).quality, '480p')
  assert.equal(firstPick(sizes.slice(0, 2), null).quality, '1080p')
  assert.equal(firstPick(sizes, 1e6), undefined)
})

test('a file goes on only where it broke off, in the same file', () => {
  assert.deepEqual(goOn(100, 500, { status: 206, range: 'bytes 100-499/500', length: '400' }), { at: 100, total: 500 })
  assert.equal(goOn(100, 500, { status: 206, range: 'bytes 100-599/600', length: '500' }), null)
  assert.equal(goOn(100, 500, { status: 206, range: 'bytes 0-499/500', length: '500' }), null)
  assert.deepEqual(goOn(100, 500, { status: 200, range: null, length: '600' }), { at: 0, total: 600 })
  assert.equal(goOn(100, 500, { status: 416, range: 'bytes */90', length: null }), null)
})

test('a copy the server began anew is told from one that goes on', () => {
  assert.equal(beganAgain({ making: true, progress: 0.4 }, { making: true, progress: 0.41 }), false)
  assert.equal(beganAgain({ making: true, progress: 0.4 }, { making: true, progress: 0 }), true)
  assert.equal(beganAgain({ making: true, progress: 0.4 }, { making: false }), true)
  assert.equal(beganAgain({ making: false }, { making: true, progress: 0 }), false)
})

test('the later place wins when both went on', () => {
  const k = { positionMs: 600000, knownMs: 60000, unsent: true }
  assert.deepEqual(placeToSend(k, { positionMs: 60000, watched: false }), { positionMs: 600000 })
  assert.deepEqual(placeToSend({ ...k, positionMs: 10000 }, { positionMs: 60000, watched: false }), { positionMs: 10000 })
  assert.equal(placeToSend(k, { positionMs: 900000, watched: false }), null)
  assert.equal(placeToSend(k, { positionMs: 0, watched: true }), null)
  assert.deepEqual(placeToSend({ ...k, watched: true }, { positionMs: 900000, watched: false }), { positionMs: 600000, watched: true })
  assert.equal(placeToSend({ ...k, unsent: false }, undefined), null)
})

test('how far one is', () => {
  assert.equal(percent({ state: 'getting', got: 50, bytes: 200 }), 25)
  assert.equal(percent({ state: 'making', got: 0, bytes: 200, progress: 0.5 }), 50)
  assert.equal(percent({ state: 'waiting', got: 0, bytes: 200 }), undefined)
})
