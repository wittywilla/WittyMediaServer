// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import test from 'node:test'
import { byName, crumbs, kindOf, lastName, matches } from './model.ts'

const said = (path, sep) => crumbs(path, sep).map((c) => [c.name, c.path])

test('a path is taken apart from the top down', () => {
  assert.deepEqual(said('/', '/'), [['/', '/']])
  assert.deepEqual(said('/srv/Films', '/'), [['/', '/'], ['srv', '/srv'], ['Films', '/srv/Films']])
  assert.deepEqual(said('C:\\Media', '\\'), [['C:', 'C:\\'], ['Media', 'C:\\Media']])
})

test('the first folder of another computer is its share, as the computer itself can’t be opened', () => {
  assert.deepEqual(said('\\\\nas\\films\\New', '\\'), [['nas\\films', '\\\\nas\\films'], ['New', '\\\\nas\\films\\New']])
})

test('a name may have the other system’s separator in it', () => {
  assert.equal(lastName('/srv/one\\two'), 'one\\two')
  assert.equal(lastName('D:\\Shows\\Harbour'), 'Harbour')
  assert.equal(lastName('/srv/ends with a space '), 'ends with a space ')
  assert.equal(lastName('/'), '/')
})

test('only an ending says what a file is', () => {
  const kind = (name) => kindOf({ name, dir: false })
  assert.deepEqual(['a.MKV', 'mkv', 'raw', 'notes.', '.srt', 'a.b.iso', 'constructor.constructor'].map(kind), ['video', 'file', 'file', 'file', 'subtitles', 'disc', 'file'])
  assert.equal(kindOf({ name: 'a.mkv', dir: true }), 'folder')
})

test('numbers in names count, and é is found however it was written', () => {
  assert.deepEqual(['Part 10', 'part 2', 'Part 1'].map((name) => ({ name })).sort(byName).map((e) => e.name), ['Part 1', 'part 2', 'Part 10'])
  assert.ok(matches('Cafe\u0301 nights', ' CAF\u00c9 '))
  assert.ok(!matches('Harbour', 'hill'))
})
