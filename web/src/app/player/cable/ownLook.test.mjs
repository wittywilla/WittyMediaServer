// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { contrast, ownVars, PALETTE } from './ownLook.ts'

const LOOKS = ['modern', 'classic', 'satellite', 'teletext', 'newspaper', 'daytime', 'latenight', 'bigpicture']
const colours = PALETTE.map(([c]) => c)

test('with no colour of their own the look is left as it is', () => {
  for (const look of LOOKS) {
    assert.equal(ownVars(look, {}), null)
    assert.equal(ownVars(look, { guideColourBg: '', guideColourText: 'red' }), null)
  }
})

test('words stay readable on any ground, button, row and highlight chosen', () => {
  for (const look of LOOKS) for (const a of colours) for (const b of colours) {
    const v = ownVars(look, { guideColourBg: a, guideColourText: b, guideColourCell: b, guideColourLive: a, guideColourHi: a, guideColourAccent: a })
    const said = `${look} ${a} ${b} ${JSON.stringify(v)}`
    for (const ground of ['--tv-panel', '--tv-second', '--tv-live']) assert.ok(contrast(v['--tv-text'], v[ground]) >= 4.5, ground + ' ' + said)
    assert.ok(contrast(v['--tv-on-highlight'], v['--tv-highlight']) >= 4.5, said)
    assert.ok(contrast(v['--tv-highlight'], v['--tv-panel']) >= 3, said)
    assert.ok(contrast(v['--tv-accent'], v['--tv-panel']) >= 3, said)
  }
})

test('one colour alone changes only what it is for', () => {
  assert.deepEqual(Object.keys(ownVars('classic', { guideColourAccent: '#ff8c1a' })), ['--tv-accent'])
})
