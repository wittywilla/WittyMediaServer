// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { cleanPolicy, effectiveChoice, mayDelete, place, placementsToSave, pushHistory, redoHistory, startHistory, stepPosition, undoHistory, wrongDefaults, kindsOf } from './model.ts'

test('a built-in theme is never deleted, and only an owner or an administrator deletes another', () => {
  assert.equal(mayDelete({ builtin: true, own: true }, 'admin'), false)
  assert.equal(mayDelete({ builtin: false, own: false }, 'adult'), false)
  assert.equal(mayDelete({ builtin: false, own: true }, 'kid'), true)
  assert.equal(mayDelete({ builtin: false, own: false }, 'admin'), true)
  assert.equal(mayDelete({}, 'admin'), false)
})

test('empty requirements require nothing, and others are kept', () => {
  const p = cleanPolicy({ required: { everyone: {}, kids: { theme: 'light', by: 'x' }, profiles: { a: {}, b: { experience: 'rail' } } } })
  assert.deepEqual(p.required, { kids: { theme: 'light' }, profiles: { b: { experience: 'rail' } } })
  assert.equal(p.profileThemes, false)
})

test('the kinds asked about are what the server names, and none is lost on saving', () => {
  assert.deepEqual(kindsOf({}), ['everyone', 'adults', 'kids', 'guests'])
  const p = { required: { guests: {}, adults: { theme: 'light' }, profiles: {} } }
  assert.deepEqual(kindsOf(p), ['everyone', 'adults', 'kids', 'guests'])
  assert.deepEqual(cleanPolicy(p).required, { adults: { theme: 'light' } })
})

test('a starting look that is not allowed is found', () => {
  assert.deepEqual(wrongDefaults({ allowed: ['rail'], default: { tv: 'aero', phone: 'rail' } }), ['tv'])
  assert.deepEqual(wrongDefaults({ allowed: [], default: { tv: 'aero' } }), [])
})

test('the person’s own choice wins over the server’s', () => {
  const all = [{ for: 'everyone', look: 'a' }, { for: 'me', look: 'b' }, { for: 'me', formFactor: 'tv', look: 'c' }]
  assert.equal(effectiveChoice(all, 'tv').look, 'c')
  assert.equal(effectiveChoice(all, 'phone').look, 'b')
})

test('a locked region is never hidden, and a person keeps only what they set', () => {
  const regions = [{ id: 'nav', label: 'Menu', locked: true, positions: ['top'] }, { id: 'clock', label: 'Clock' }]
  assert.deepEqual(place(regions, {}, 'nav', { visible: false, position: 'left' }), { nav: {} })
  const shown = { nav: { position: 'top' }, clock: { visible: false } }
  assert.deepEqual(placementsToSave('device', shown, {}, ['clock']), { clock: { visible: false } })
  assert.deepEqual(placementsToSave('everyone', shown, {}, []), shown)
})

test('undo and redo walk the same changes, and a new change forgets what was undone', () => {
  let h = pushHistory(pushHistory(startHistory(1), 2), 3)
  h = undoHistory(h)
  assert.equal(h.now, 2)
  assert.equal(redoHistory(h).now, 3)
  assert.deepEqual(pushHistory(h, 4).future, [])
  assert.equal(stepPosition(['a', 'b'], 'b', 1), 'a')
  assert.equal(stepPosition(['a', 'b'], undefined, -1), 'b')
})
