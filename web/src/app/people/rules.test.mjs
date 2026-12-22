// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { canLimit, canLimitStreaming, canManage, kbpsOf, mayEditNames, mayEditSelf, passwordMin, rolesToAdd, pinOf, triesOf } from './rules.ts'

const who = (id, role) => ({ id, role })

test('only grown ups manage, and an adult only kids', () => {
  assert.equal(canManage(who('1', 'admin'), who('2', 'admin')), true)
  assert.equal(canManage(who('1', 'adult'), who('2', 'kids')), true)
  for (const role of ['admin', 'adult', 'guest', 'something']) assert.equal(canManage(who('1', 'adult'), who('2', role)), false)
  for (const role of ['kids', 'guest', 'something', undefined]) assert.equal(canManage(who('1', role), who('2', 'kids')), false)
})

test('nobody limits themselves or an administrator', () => {
  assert.equal(canLimit(who('1', 'admin'), who('1', 'adult')), false)
  assert.equal(canLimit(who('1', 'admin'), who('2', 'admin')), false)
  assert.equal(canLimit(who('1', 'admin'), who('2', 'guest')), true)
  assert.equal(canLimitStreaming(who('1', 'adult'), who('2', 'kids')), false)
})

test('what may be added, and how long a password is', () => {
  assert.deepEqual(rolesToAdd('adult'), ['kids'])
  assert.deepEqual(rolesToAdd('kids'), [])
  assert.deepEqual(rolesToAdd('something'), [])
  assert.equal(passwordMin('kids'), 4)
  assert.equal(passwordMin('adult'), 8)
  assert.equal(passwordMin('something'), 8)
})

test('editing yourself fails closed', () => {
  assert.equal(mayEditSelf('kids', undefined), false)
  assert.equal(mayEditSelf('kids', {}), false)
  assert.equal(mayEditSelf('adult', { editProfile: false }), false)
  assert.equal(mayEditSelf('admin', undefined), true)
  assert.equal(mayEditNames('kids', { editProfile: true }), false)
})

test('a streaming limit', () => {
  assert.equal(kbpsOf('', 1000000), 0)
  assert.equal(kbpsOf('2,5', 1000000), 2500)
  assert.equal(kbpsOf('-1', 1000000), undefined)
  assert.equal(kbpsOf('2000', 1000000), undefined)
})

test('a pairing PIN is six digits, and nothing else is sent', () => {
  assert.equal(pinOf(' 123 456 '), '123456')
  for (const bad of ['', '12345', '1234567', '12345a']) assert.equal(pinOf(bad), null, bad)
})

test('tries left are said only when the server says them', () => {
  assert.equal(triesOf({ triesLeft: 2 }), 2)
  for (const none of [null, {}, { triesLeft: -1 }, { triesLeft: '3' }]) assert.equal(triesOf(none), undefined)
})
