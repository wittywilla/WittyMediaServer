// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import test from 'node:test'
import { changing, libraryOf, merged, musicLibraries, reasonsOf } from './tidyRules.ts'

const item = (title, songs = 1) => ({ id: title, kind: 'artist', title, artist: title, songs })
const p = (key, more = {}) => ({ key, kind: 'artist', name: key, names: [key], artist: '', items: [item(key)], reasons: [], ...more })

test('only libraries of music, and the one asked for when it is one', () => {
  const all = [{ id: '1', kind: 'movies' }, { id: '2', kind: 'music' }, { id: '3', kind: 'music' }, { id: '4', kind: 'audiobooks' }]
  const music = musicLibraries(all)
  assert.deepEqual(music.map((l) => l.id), ['2', '3'])
  assert.equal(libraryOf('3', music), '3')
  assert.equal(libraryOf('1', music), '2')
  assert.equal(libraryOf(null, music), '2')
  assert.equal(libraryOf('2', []), '')
})

test('what is decided keeps its place; the rest is as the server has it now', () => {
  const was = [p('a'), p('b'), p('c')]
  const now = [p('d'), p('c', { name: 'C' })]
  const list = merged(was, now, new Map([['a', { batch: 'x' }]]))
  assert.deepEqual(list.map((x) => x.key), ['a', 'c', 'd'], 'b went with the change')
  assert.equal(list[1].name, 'C')
  assert.deepEqual(merged(list, [p('a'), ...now], new Map()).map((x) => x.key), ['a', 'c', 'd'], 'undone, it is where it was')
  assert.deepEqual(merged([], now, new Map()), now)
})

test('what changes depends on the name that is kept', () => {
  const two = p('x', { names: ['The Boats', 'Boats'], items: [item('The Boats'), item('Boats')] })
  assert.deepEqual(changing(two, 'The Boats').map((i) => i.title), ['Boats'])
  assert.deepEqual(changing(two, 'boats').map((i) => i.title), ['The Boats'])
  const discs = p('y', { kind: 'album', items: [item('Storm (Disc 1)'), item('Storm (Disc 2)')] })
  assert.equal(changing(discs, 'Storm').length, 2)
  assert.equal(changing(p('z', { kind: 'oneArtist' }), 'z').length, 1)
})

test('reasons come in one order, and one that is new here is left out', () => {
  assert.deepEqual(reasonsOf({ reasons: ['numbersFit', 'moon', 'the'] }), ['the', 'numbersFit'])
})
