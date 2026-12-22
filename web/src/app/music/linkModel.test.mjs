// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import test from 'node:test'
import { mayChooseVideo, mayTie, placeIn } from './linkModel.ts'

test('tying needs the server to say yes', () => {
  assert.equal(mayTie(null), false)
  assert.equal(mayTie(undefined), false)
  assert.equal(mayTie({}), false)
  assert.equal(mayTie({ canEdit: false }), false)
  assert.equal(mayTie({ canEdit: true }), true)
})

test('saying a song’s video, or that it has none, takes an administrator and the server’s yes', () => {
  assert.equal(mayChooseVideo({ canEdit: true }, 'admin'), true)
  assert.equal(mayChooseVideo({ canEdit: true }, 'adult'), false)
  assert.equal(mayChooseVideo({ canEdit: true }, undefined), false)
  assert.equal(mayChooseVideo({ canEdit: false }, 'admin'), false)
  assert.equal(mayChooseVideo(null, 'admin'), false)
})

test('the same place on the other side', () => {
  assert.equal(placeIn('video', 10, 5000, 200), 15)
  assert.equal(placeIn('song', 15, 5000, 200), 10)
  assert.equal(placeIn('song', 2, 5000, 200), undefined)
  assert.equal(placeIn('video', 10, undefined, 200), undefined)
})
