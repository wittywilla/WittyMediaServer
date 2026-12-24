// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import test from 'node:test'

const kept = new Map()
globalThis.localStorage = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, v), removeItem: (k) => void kept.delete(k), key: (i) => [...kept.keys()][i], get length() { return kept.size } }
const { DEFAULT_VIEW, globalView, loadView, onGlobalView, saveView, takeGlobalView } = await import('../../player/viewPrefs.ts')

test('what the account keeps is what a player opens with, and the disc choices of this browser stay', () => {
  saveView(1, loadView(1).prefs, { driveSounds: !DEFAULT_VIEW.driveSounds, seekBar: false }, 'global')
  takeGlobalView({ hideAfter: 6 })
  const now = globalView()
  assert.equal(now.hideAfter, 6)
  assert.equal(now.seekBar, true, 'another person’s choice doesn’t stay')
  assert.equal(now.driveSounds, !DEFAULT_VIEW.driveSounds)
})

test('a change for every video is told to the account, one for a single video isn’t', () => {
  const told = []
  const off = onGlobalView((p) => told.push(p))
  saveView(2, loadView(2).prefs, { picture: 'fill' }, 'global')
  saveView(3, loadView(3).prefs, { picture: 'fit' }, 'item')
  saveView(4, loadView(4).prefs, { stereo: 'sbs' }, 'global')
  off()
  saveView(2, loadView(2).prefs, { picture: 'fit' }, 'global')
  assert.deepEqual(told, [{ picture: 'fill' }])
})
