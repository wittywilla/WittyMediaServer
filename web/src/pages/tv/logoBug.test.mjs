// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The channel logo over the picture: which stretch the picture is at, and whether the logo shows over it.
import { test } from 'node:test'
import assert from 'node:assert/strict'

const { bugOver, bugShows, cleanBug, DEFAULT_BUG, screenAt, screenOf } = await import('./logoBug.ts')

const parts = [
  { start: 0, end: 600, screen: 'programme' },
  { start: 600, end: 660, screen: 'commercial' },
  { start: 660, end: 670, screen: 'bumper' },
  { start: 670, end: 1200, screen: 'programme' },
  { start: 1200, end: 1260, screen: 'slate' },
]

test('the stretch at a moment, ends belonging to the next', () => {
  assert.equal(screenAt(parts, 0), 'programme')
  assert.equal(screenAt(parts, 599.9), 'programme')
  assert.equal(screenAt(parts, 600), 'commercial')
  assert.equal(screenAt(parts, 665), 'bumper')
  assert.equal(screenAt(parts, 1259), 'slate')
  assert.equal(screenAt(parts, 1260), null)
  assert.equal(screenAt(parts, null), null)
  assert.equal(screenAt(undefined, 5), null)
})

test('by default it shows over programmes and leaves for commercials and bumpers', () => {
  assert.equal(bugShows(DEFAULT_BUG, parts, 100), true)
  assert.equal(bugShows(DEFAULT_BUG, parts, 610), false)
  assert.equal(bugShows(DEFAULT_BUG, parts, 665), false)
  assert.equal(bugShows(DEFAULT_BUG, parts, 700), true)
  assert.equal(bugShows(DEFAULT_BUG, parts, 1210), false)
})

test('off, or no bug at all, shows nothing', () => {
  assert.equal(bugShows({ ...DEFAULT_BUG, on: false }, parts, 100), false)
  assert.equal(bugShows(undefined, parts, 100), false)
})

test('outside the stretches it goes by what the tune answer says is playing', () => {
  assert.equal(bugShows(DEFAULT_BUG, parts, 5000, { kind: 'show' }), true)
  assert.equal(bugShows(DEFAULT_BUG, parts, 5000, { kind: 'filler', role: 'ad' }), false)
  assert.equal(bugShows(DEFAULT_BUG, parts, 5000, null), false)
  assert.equal(screenOf({ kind: 'filler', role: 'pad' }), 'commercial')
  assert.equal(screenOf({ kind: 'filler', role: 'pre' }), 'bumper')
  assert.equal(screenOf({ kind: 'slate' }), 'slate')
})

test('a draft is put into the bounds and order the server keeps', () => {
  assert.deepEqual(cleanBug(undefined), DEFAULT_BUG)
  assert.deepEqual(cleanBug({ opacity: 3, size: 99, corner: 'middle', over: ['slate', 'programme', 'news'] }),
    { on: true, corner: 'bottom-right', opacity: 10, size: 20, over: ['programme', 'slate'] })
  assert.equal(cleanBug({ opacity: 42.6 }).opacity, 43)
})

test('always: up over everything but commercials and bumpers, even before it knows what is on', () => {
  const always = { ...DEFAULT_BUG, over: [], always: true }
  assert.equal(bugShows(always, parts, 100), true)
  assert.equal(bugShows(always, parts, 610), false)
  assert.equal(bugShows(always, parts, 665), false)
  assert.equal(bugShows(always, parts, 1210), true)
  assert.equal(bugShows(always, parts, 5000), true)
  assert.equal(bugShows(always, parts, 5000, { kind: 'filler', role: 'ad' }), false)
  assert.equal(bugOver({ ...always, on: false }, 'programme'), false)
  assert.equal(bugOver(DEFAULT_BUG, null), false)
  assert.deepEqual(cleanBug(always).always, true)
  assert.equal('always' in cleanBug(DEFAULT_BUG), false)
})
