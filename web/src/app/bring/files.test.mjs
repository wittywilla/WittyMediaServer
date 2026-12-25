// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { choose, pathEnd, sameName, trimmed } from './files.ts'

const f = (name, size = 10) => ({ name, size })
const names = (c) => c.send.map((x) => x.name)

test('of a whole folder only the database is sent', () => {
  const folder = [f('com.plexapp.plugins.library.blobs.db'), f('com.plexapp.plugins.library.db-2024-01-02'), f('com.plexapp.plugins.library.db'), f('com.plexapp.plugins.library.db-wal', 0)]
  assert.deepEqual(choose('sections', folder), { send: [folder[2]] })
  assert.deepEqual(names(choose('items', [f('library.db'), f('jellyfin.db'), f('playback.db')])), ['library.db', 'jellyfin.db'])
  assert.deepEqual(names(choose('player', [f('MyVideos99.db'), f('MyVideos131.db'), f('Textures13.db')])), ['MyVideos131.db'])
})

test('a copy made while the server ran is told, and so is a folder without a database', () => {
  assert.equal(choose('items', [f('jellyfin.db'), f('jellyfin.db-wal', 4096)]).problem, 'running')
  assert.equal(choose('items', [f('a.txt'), f('b.txt')]).problem, 'none')
  assert.equal(choose('list', []).problem, 'none')
})

test('one file is sent whatever it is called', () => {
  assert.deepEqual(names(choose('sections', [f('my copy.db')])), ['my copy.db'])
})

test('an .nfo is sent only when it says what somebody did, without its bulk', () => {
  assert.equal(trimmed('<movie><title>Paper Boats</title><plot>Long</plot></movie>'), undefined)
  assert.equal(
    trimmed('<movie><title>Paper Boats</title><plot>Long\ntext</plot><actor><name>A</name></actor><thumb aspect="poster">x</thumb><playcount>1</playcount></movie>'),
    '<movie><title>Paper Boats</title><playcount>1</playcount></movie>')
  assert.equal(pathEnd('Films/Paper Boats (2020)/movie.nfo'), 'Paper Boats (2020)/movie.nfo')
})

test('people are matched by name, whatever the capitals', () => {
  const accounts = [{ id: '1', name: 'ann' }, { id: '2', name: 'b', displayName: 'Bob' }]
  assert.equal(sameName('Ann', accounts), '1')
  assert.equal(sameName('bob', accounts), '2')
  assert.equal(sameName('Cleo', accounts), '')
  assert.equal(sameName(undefined, accounts), '')
})
