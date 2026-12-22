// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { clock, nextPin, secondsUntil } from './time.ts'

test('counting down', () => {
  assert.equal(secondsUntil(0, 5000), 0)
  assert.equal(secondsUntil(5000, 9000), 0)
  assert.equal(secondsUntil(5001, 4000), 2)
  assert.equal(clock(5), '0:05')
  assert.equal(clock(245), '4:05')
  assert.equal(clock(3720), '1:02:00')
})

test('the next PIN', () => {
  assert.equal(nextPin(0, 100), 0)
  assert.equal(nextPin(1000, 1000), 31000)
  assert.equal(nextPin(1000, 32000), 61000)
})
