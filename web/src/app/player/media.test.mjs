// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { clock, isHls, playPath, progressOf, soundOnly } from './media.ts'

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
  assert.equal(playPath('42', true), '/play/42')
  assert.equal(playPath('a/b', false), '/play/a%2Fb?from=start')
})
