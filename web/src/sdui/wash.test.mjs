// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { colourOf, contrast, over, washColour } from './wash.ts'

const dark = colourOf('#0f1115'), ink = colourOf('#eef0f4'), soft = colourOf('#a9afbd')

test('colours are read as themes and browsers write them', () => {
  assert.deepEqual(colourOf('#fff'), [255, 255, 255, 1])
  assert.deepEqual(colourOf('rgb(1, 2, 3)'), [1, 2, 3, 1])
  assert.deepEqual(colourOf('rgb(1 2 3 / 0.5)'), [1, 2, 3, 0.5])
  assert.deepEqual(colourOf('color(srgb 1 0 0)'), [255, 0, 0, 1])
  assert.equal(colourOf('oklch(1 0 0)'), null)
})

test('a wash is never more than 16% and keeps the words at 4.5 to 1', () => {
  assert.equal(washColour('#204080', dark, [ink, soft]), 'rgb(32 64 128 / 0.16)')
  for (const accent of ['#ffffff', '#ffd000', '#00ff88']) {
    const got = washColour(accent, dark, [ink, soft])
    assert.ok(got, accent)
    const on = over(colourOf(got), dark)
    assert.ok(contrast(ink, on) >= 4.5 && contrast(soft, on) >= 4.5, accent)
  }
})

test('words with little contrast to spare get a weaker wash, or none', () => {
  const faint = colourOf('#767b85') // about 4.4 on the dark ground: it may lose none of it
  assert.equal(washColour('#ffffff', dark, [faint]), null)
  assert.equal(washColour('#000000', dark, [faint]), 'rgb(0 0 0 / 0.16)') // a darker wash costs light words nothing
})

test('no colour, no wash', () => {
  assert.equal(washColour(undefined, dark, [ink]), null)
  assert.equal(washColour('red', dark, [ink]), null)
})
