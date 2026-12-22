// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { bareLines, lrcOf, stamp } from './lrc.ts'

test('times are written as minutes, seconds and hundredths', () => {
  assert.equal(stamp(0), '[00:00.00]')
  assert.equal(stamp(61_234), '[01:01.23]')
  assert.equal(stamp(-5), '[00:00.00]')
  assert.equal(lrcOf([{ atMs: 1000, text: 'one' }]), '[00:01.00]one')
})

test('tapping along starts from the words alone', () => {
  assert.deepEqual(bareLines('[ar:x]\n[00:01.00] one\n\ntwo\n'), ['one', 'two'])
})
