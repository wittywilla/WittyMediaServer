// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { toChange, toChoices } from './preferences.ts'

const kept = {
  autoSkip: { intros: true, recaps: false, credits: true, adverts: false, previews: false, others: false, asFileSays: false },
  content: { violence: 'skip', language: 'mute', nudity: 'warn', sex: 'play', drugs: 'play', frightening: 'play', flashing: 'skip', discrimination: 'play', other: 'play', atLeast: 'moderate' },
  gameTitles: 'both', canvases: false, posterTilt: false, keyLegend: false, legalNotes: true, activityButton: false, spoilers: 'shown', together: false, updateLater: '0.11.0',
}

test('what the server keeps is what the player and the pages read', () => {
  const c = toChoices(kept)
  assert.deepEqual(c.autoSkip, { intro: true, recap: false, credits: true, adverts: false, preview: false, custom: false, fileAuto: false })
  assert.equal(c.contentFilters.violence, 'skip')
  assert.equal(c.contentFilters.sex, 'off')
  assert.equal(c.contentFilters.minSeverity, 2)
  assert.equal(c.activityHidden, true)
  assert.equal(c.posterTilt, false)
})

test('every choice goes back to the server as it came', () => {
  const back = Object.assign({}, ...Object.entries(toChoices(kept)).map(([name, value]) => toChange(name, value)))
  assert.deepEqual(back, kept)
})

test('a choice taken away starts again as it did', () => {
  assert.deepEqual(toChange('posterTilt', null), { posterTilt: true })
  assert.deepEqual(toChange('keyLegend', null), { keyLegend: true })
  assert.deepEqual(toChange('gameTitles', null), { gameTitles: 'romanized' })
  assert.deepEqual(toChange('activityHidden', null), { activityButton: true })
  assert.deepEqual(toChange('updateLater', null), { updateLater: '' })
  const { autoSkip } = toChange('autoSkip', null)
  assert.equal(autoSkip.intros, false)
  assert.equal(autoSkip.asFileSays, true)
  assert.equal(toChange('contentFilters', null).content.violence, 'play')
})

test('what the server has no place for stays on the device', () => {
  assert.equal(toChange('navLook', { a: 1 }), undefined)
})
