// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Which music plays: kept while its address is the same, replaced when it differs, stopped when left out.
// (No sound here: nothing is played, only decided.)
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { musicLoops, planMusic } from './music.ts'

const a = { url: '/api/v2/m/a.m3u8', token: '1' }
const b = { url: '/api/v2/m/b.m3u8', token: '2' }

test('the same address keeps the song going, even under a new token', () => {
  assert.deepEqual(planMusic(a, { ...a, token: '9' }), { next: a, changed: false })
})

test('another address replaces it', () => {
  assert.deepEqual(planMusic(a, b), { next: b, changed: true })
  assert.deepEqual(planMusic(null, a), { next: a, changed: true })
})

test('an answer without music stops it, and nothing stays nothing', () => {
  assert.deepEqual(planMusic(a, null), { next: null, changed: true })
  assert.deepEqual(planMusic(null, null), { next: null, changed: false })
})

test('music repeats when the disc says so, until it says otherwise or the music is gone', () => {
  assert.equal(musicLoops(false, { loop: true }, true), true)
  assert.equal(musicLoops(true, undefined, true), true)
  assert.equal(musicLoops(true, { loop: false }, true), false)
  assert.equal(musicLoops(true, undefined, false), false)
})
