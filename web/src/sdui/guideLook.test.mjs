// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { lookVars, previewLeft, previewWide, secondLine } from './guideLook.ts'

const shape = { name: 'newspaper', rows: [60, 62, 72], column: [64, 200, 280], preview: 0.34, tall: 0.46, left: false, art: false, details: false, rowHighlight: false, family: 'serif', numbers: 'serif', capitals: false, weight: 700, corner: '', edges: 'rules', rule: 1, stripes: false, title: 'pageTitle' }
const tones = { background: '#f5f0e4ff', text: '#1b1813ff', soft: '#4d463aff', cellText: '#000000ff', cellSoft: '#333333ff', liveText: '#111111ff', liveSoft: '#444444ff', secondPanel: '#eae3d2ff' }

test('a look becomes the variables a guide is drawn with', () => {
  const v = lookVars({ shape, tones }, { name: 'newspaper', density: 'large' }, 1, false)
  assert.equal(v['--g-second-panel'], '#eae3d2ff')
  assert.equal(v['--g-row'], '62px')
  assert.equal(v['--g-column'], '200px')
  assert.match(v['--g-family'], /Witty Serif/)
  assert.equal(v['--g-corner'], '0px')
})

test('a typeface chosen is used for the words and the numbers', () => {
  const v = lookVars({ shape, tones }, { name: 'newspaper', typeface: 'mono' }, 1, false)
  assert.match(v['--g-family'], /Witty Mono/)
  assert.match(v['--g-numbers'], /Witty Mono/)
  assert.equal(lookVars({ shape, tones }, { name: 'newspaper', typeface: 'plain' }, 1, false)['--g-family'], 'inherit')
})

test('softer words are the full colour for a person who asked for more contrast', () => {
  const v = lookVars({ shape, tones }, undefined, 0, true)
  assert.deepEqual([v['--g-soft'], v['--g-cell-soft'], v['--g-live-soft']], [tones.text, tones.cellText, tones.liveText])
})

test('the preview is as wide as was asked, else its shape’s share', () => {
  assert.equal(previewWide(shape, { width: 460 }, false), 'calc(460px * var(--sdui-pt, 1))')
  assert.equal(previewWide(shape, {}, false), '34%')
  assert.equal(previewWide(shape, {}, true), '100%')
  assert.equal(previewWide({ ...shape, name: 'compact' }, {}, true), '60%')
})

test('the side chosen wins over the shape’s own, and a slot’s second line follows the look', () => {
  assert.equal(previewLeft({ ...shape, left: true }, { name: 'x', side: 'right' }), false)
  assert.equal(previewLeft({ ...shape, left: true }, { name: 'x' }), true)
  assert.equal(secondLine(shape, { name: 'x' }), 'subtitle')
  assert.equal(secondLine(shape, { name: 'x', episodes: false }), null)
  assert.equal(secondLine({ details: true }, { name: 'x', episodes: false }), null)
  assert.equal(secondLine({ details: true }, { name: 'x' }), 'details')
})
