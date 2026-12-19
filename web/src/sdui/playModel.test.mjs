// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'
import { buttonsOf } from './model.ts'
import { arrangeTabs, consolesOf, dotFor, focusedOf, onConsole } from './playModel.ts'

test('the detail panel is about the focused item, else the first', () => {
  const items = [{ id: 'a' }, { id: 'b' }]
  assert.equal(focusedOf(items, 'b').id, 'b')
  assert.equal(focusedOf(items, 'gone').id, 'a')
  assert.equal(focusedOf([], 'a'), undefined)
})

test('an action carries the key it is drawn with, and its words as the app says them', () => {
  const go = { type: 'navigate', to: '/x' }
  const b = buttonsOf([{ id: 'p', label: 'Resume', glyph: 'a', primary: true, action: go }, { id: 'o', label: 'Options', action: go }])
  assert.deepEqual(b.map((x) => [x.id, x.label, x.glyph]), [['p', 'Resume', 'a'], ['o', 'Options', undefined]])
  assert.deepEqual(buttonsOf(undefined), [])
})

test('the card style\'s tones decide the dot, and a badge with none is off', () => {
  assert.equal(dotFor('Playing'), 'on')
  assert.equal(dotFor('Online'), 'on')
  assert.equal(dotFor('Away'), 'away')
  assert.equal(dotFor('Offline'), 'off')
  assert.equal(dotFor('Busy'), 'off')
  assert.equal(dotFor(''), 'off')
})

test('a games row offers its consoles, most games first, and narrows to one', () => {
  const game = (id, console) => ({ type: 'Card', id, props: console ? { console } : {} })
  const row = [game('g1', 'SNES'), game('g2', 'NES'), game('g3', 'SNES'), game('g4')]
  assert.deepEqual(consolesOf(row), [{ name: 'SNES', count: 2 }, { name: 'NES', count: 1 }])
  assert.equal(onConsole(row, 'SNES').length, 2)
  assert.equal(onConsole(row, '').length, 4)
  assert.deepEqual(consolesOf([game('g1', 'SNES')]), [])
})

test('tabs follow the person’s order and leave out those hidden, but never the one showing', () => {
  const t = ['recent', 'classics', 'consoles', 'together'].map((value) => ({ value }))
  assert.deepEqual(arrangeTabs(t, ['consoles', 'recent']).map((x) => x.value), ['consoles', 'recent', 'classics', 'together'])
  assert.deepEqual(arrangeTabs(t, [], ['together', 'recent'], 'recent').map((x) => x.value), ['recent', 'classics', 'consoles'])
  assert.deepEqual(arrangeTabs(t).map((x) => x.value), ['recent', 'classics', 'consoles', 'together'])
})
