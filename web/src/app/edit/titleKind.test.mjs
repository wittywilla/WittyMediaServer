// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { mayChooseKind, titleAddress } from './rules.ts'

test('only an administrator may choose between film and series', () => {
  assert.equal(mayChooseKind({ role: 'admin' }, 'movie', true), true)
  assert.equal(mayChooseKind({ role: 'admin' }, 'show', true), true)
  for (const role of ['adult', 'kids', 'guest', '']) assert.equal(mayChooseKind({ role }, 'movie', true), false)
  assert.equal(mayChooseKind(null, 'movie', true), false)
})

test('no choice for an episode or another kind, or without the route', () => {
  for (const kind of ['episode', 'track', '']) assert.equal(mayChooseKind({ role: 'admin' }, kind, true), false)
  assert.equal(mayChooseKind({ role: 'admin' }, 'movie', false), false)
})

test('a title’s new address follows what it is filed as', () => {
  assert.equal(titleAddress('show', '5'), '/show/5')
  assert.equal(titleAddress('item', 'a b'), '/item/a%20b')
})
