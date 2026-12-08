// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'
import { nextChannel, pickSlot, programmeShare } from './miniLogic.ts'

test('the newest place that wants a channel gets the picture', () => {
  const a = { key: '1' }, b = { key: '2' }, none = { key: '' }
  assert.equal(pickSlot([a, b, none]), b)
  assert.equal(pickSlot([none]), undefined)
  assert.equal(pickSlot([]), undefined)
})

test('the mini player keeps the picture over a page opened after it', () => {
  const mini = { key: '1', mini: true }, preview = { key: '2' }
  assert.equal(pickSlot([mini, preview]), mini)
  assert.equal(pickSlot([preview, mini]), mini)
})

test('a mini player that has let its channel go gives the picture back', () => {
  const mini = { key: '', mini: true }, preview = { key: '2' }
  assert.equal(pickSlot([mini, preview]), preview)
})

test('channel up and down go round the ends and skip encrypted channels', () => {
  const list = [{ key: 'a' }, { key: 'b', encrypted: 'yes' }, { key: 'c' }]
  assert.equal(nextChannel(list, 'a', 1)?.key, 'c')
  assert.equal(nextChannel(list, 'c', 1)?.key, 'a')
  assert.equal(nextChannel(list, 'a', -1)?.key, 'c')
})

test('a channel not in the list goes to the first or the last', () => {
  const list = [{ key: 'a' }, { key: 'c' }]
  assert.equal(nextChannel(list, 'x', 1)?.key, 'a')
  assert.equal(nextChannel(list, 'x', -1)?.key, 'c')
})

test('with nothing else to go to there is no next channel', () => {
  assert.equal(nextChannel([{ key: 'a' }], 'a', 1), null)
  assert.equal(nextChannel([], 'a', 1), null)
  assert.equal(nextChannel([{ key: 'b', encrypted: 'yes' }], 'a', 1), null)
})

test('the programme line runs from its start to its end', () => {
  assert.equal(programmeShare({ start: 100, end: 200 }, 150), 0.5)
  assert.equal(programmeShare({ start: 100, end: 200 }, 50), 0)
  assert.equal(programmeShare({ start: 100, end: 200 }, 250), 1)
  assert.equal(programmeShare(null, 150), null)
  assert.equal(programmeShare({ start: 100, end: 100 }, 150), null)
})
