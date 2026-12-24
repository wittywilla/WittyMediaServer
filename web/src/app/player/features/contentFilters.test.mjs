// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { contentStep } from './contentFilters.ts'

const kinds = ['violence', 'language', 'nudity', 'sex', 'drugs', 'frightening', 'flashing', 'discrimination', 'other']
const chosen = (over) => Object.fromEntries(kinds.map((k) => [k, over[k] ?? { action: 'off', from: 1 }]))
const mark = (category, start, end, severity = 0) => ({ category, severity, startMs: start * 1000, endMs: end * 1000, action: 'warn' })
const at = (now, filters, over, more = {}) => contentStep(filters, chosen(over), { now, duration: 100, maySteer: true, ...more })
const nothing = { skipTo: null, mute: false, warn: null }

test('nothing happens for a kind that is off, or outside a marked part', () => {
  assert.deepEqual(at(15, [mark('violence', 10, 20)], {}), nothing)
  assert.deepEqual(at(30, [mark('violence', 10, 20)], { violence: { action: 'skip', from: 1 } }), nothing)
})

test('only marks at least as strong as asked count, and one that says no strength always does', () => {
  const skip = { violence: { action: 'skip', from: 2 } }
  assert.equal(at(15, [mark('violence', 10, 20, 1)], skip).skipTo, null)
  assert.equal(at(15, [mark('violence', 10, 20, 2)], skip).skipTo, 20)
  assert.equal(at(15, [mark('violence', 10, 20, 0)], skip).skipTo, 20)
})

test('overlapping and touching parts are skipped in one go, and one that runs to the end goes to the end', () => {
  const skip = { violence: { action: 'skip', from: 1 }, language: { action: 'skip', from: 1 } }
  const marks = [mark('language', 18, 30), mark('violence', 10, 20), mark('violence', 30, 35)]
  assert.equal(at(12, marks, skip).skipTo, 35)
  assert.equal(at(35, marks, skip).skipTo, null)
  assert.equal(at(95, [mark('violence', 90, 99.5)], skip).skipTo, 100)
  assert.equal(at(95, [mark('violence', 90, 130)], skip).skipTo, 100)
})

test('who may not steer a watch party has the part muted instead', () => {
  assert.deepEqual(at(15, [mark('violence', 10, 20)], { violence: { action: 'skip', from: 1 } }, { maySteer: false }), { ...nothing, mute: true })
})

test('mute holds only inside the part', () => {
  const mute = { language: { action: 'mute', from: 1 } }
  const marks = [mark('language', 10, 20)]
  assert.equal(at(9, marks, mute).mute, false)
  assert.equal(at(10, marks, mute).mute, true)
  assert.equal(at(19.9, marks, mute).mute, true)
  assert.equal(at(20, marks, mute).mute, false)
})

test('a warning comes a few seconds ahead and stays while the part lasts', () => {
  const warn = { drugs: { action: 'warn', from: 1 } }
  const marks = [mark('drugs', 10, 20)]
  assert.equal(at(4, marks, warn).warn, null)
  assert.deepEqual(at(6, marks, warn).warn, { kinds: ['drugs'], inside: false })
  assert.deepEqual(at(12, marks, warn).warn, { kinds: ['drugs'], inside: true })
  assert.equal(at(20, marks, warn).warn, null)
})

test('a kind this player does not know goes by other', () => {
  assert.equal(at(15, [mark('spiders', 10, 20)], { other: { action: 'skip', from: 1 } }).skipTo, 20)
})
