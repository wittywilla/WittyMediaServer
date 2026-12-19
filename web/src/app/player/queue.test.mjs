// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { canStep, entryLine, isPlaying, moveTo, nextRepeat, previousOrRestart, upNext } from './queue.ts'

const entry = (n, more = {}) => ({ entryId: 'e' + n, itemId: 'i' + n, title: 'Song ' + n, kind: 'track', hasVideo: false, runtimeMs: 1000, played: false, ...more })
const queue = (current, more = {}) => ({ version: 1, items: [entry(1), entry(2), entry(3)], current, shuffle: false, repeat: 'off', ...more })

test('Previous goes back an entry in the first 3 seconds, and starts again after', () => {
  assert.equal(previousOrRestart(0), 'previous')
  assert.equal(previousOrRestart(3), 'previous')
  assert.equal(previousOrRestart(3.1), 'restart')
})

test('up next is what comes after the current entry', () => {
  assert.deepEqual(upNext(queue('e1')).map((e) => e.entryId), ['e2', 'e3'])
  assert.deepEqual(upNext(queue('e3')), [])
  assert.deepEqual(upNext(queue(undefined)).map((e) => e.entryId), ['e1', 'e2', 'e3'])
  assert.deepEqual(upNext(null), [])
})

test('Next and Previous stop at the ends unless the queue repeats', () => {
  assert.deepEqual(canStep(queue('e1')), { previous: false, next: true })
  assert.deepEqual(canStep(queue('e3')), { previous: true, next: false })
  assert.deepEqual(canStep(queue('e3', { repeat: 'all' })), { previous: true, next: true })
  assert.deepEqual(canStep(queue(undefined)), { previous: false, next: false })
})

test('the queue is about the title playing only when its current entry is that title', () => {
  assert.equal(isPlaying(queue('e2'), 'i2'), true)
  assert.equal(isPlaying(queue('e2'), 'i9'), false)
  assert.equal(isPlaying(null, 'i2'), false)
})

test('an entry reads as its title and what it is from', () => {
  assert.equal(entryLine({ title: 'Song 1', subtitle: 'Band' }), 'Song 1, Band')
  assert.equal(entryLine({ title: 'Song 1' }), 'Song 1')
})

test('an entry moves one place, and not past an end', () => {
  assert.equal(moveTo(queue('e1'), 'e2', -1), 0)
  assert.equal(moveTo(queue('e1'), 'e1', -1), null)
  assert.equal(moveTo(queue('e1'), 'e3', 1), null)
  assert.equal(moveTo(queue('e1'), 'e9', 1), null)
})

test('Repeat goes round off, all, one', () => {
  assert.equal(nextRepeat('off'), 'all')
  assert.equal(nextRepeat('all'), 'one')
  assert.equal(nextRepeat('one'), 'off')
})
