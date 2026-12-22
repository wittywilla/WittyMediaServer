// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { cantStart, ruleChanged, ruleOf } from './convertModel.ts'

const lib = { id: '1', name: 'x', kind: 'movies', items: 1, readOnly: false, policy: { preset: 'compatible' }, output: 'keep', allowWrites: false, auto: false, saved: true }

test('a conversion starts only from a saved, unblocked recipe while converting is on', () => {
  assert.equal(cantStart(true, lib, false, false), '')
  assert.equal(cantStart(false, lib, false, false), 'off')
  assert.equal(cantStart(true, { ...lib, readOnly: true }, false, false), 'blocked')
  assert.equal(cantStart(true, { ...lib, blocked: 'no' }, false, false), 'blocked')
  assert.equal(cantStart(true, lib, false, true), 'going')
  assert.equal(cantStart(true, lib, true, false), 'dirty')
  assert.equal(cantStart(true, { ...lib, saved: false }, false, false), 'unsaved')
})

test('choosing to replace the originals is a change to save', () => {
  assert.equal(ruleChanged(ruleOf(lib), lib), false)
  assert.equal(ruleChanged({ ...ruleOf(lib), output: 'replace' }, lib), true)
})
