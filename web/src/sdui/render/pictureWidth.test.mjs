// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import test from 'node:test'
import { fitted } from './pictureWidth.ts'

const url = '/api/v2/pictures/7-backdrop?w=3840'

test('a wide picture is asked for as the window shows it, and never larger than was sent', () => {
  assert.equal(fitted(url, { width: 1440, height: 700, ratio: 1 }), '/api/v2/pictures/7-backdrop?w=1920')
  assert.equal(fitted(url, { width: 1920, height: 900, ratio: 2 }), url)
  assert.equal(fitted('/x?w=640', { width: 1440, height: 700, ratio: 1 }), '/x?w=640')
  assert.equal(fitted('/x', { width: 100, height: 100, ratio: 1 }), '/x')
})

test('a tall box counts by its height, since it shows the middle of the picture', () => {
  assert.equal(fitted(url, { width: 390, height: 700, ratio: 2 }), '/api/v2/pictures/7-backdrop?w=2560')
})
