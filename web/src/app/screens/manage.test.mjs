// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { aboutPage, bookOf, isMusic, manageEntries } from './manage.ts'

const libraries = [{ id: '1', type: 'movies' }, { id: '2', type: 'music' }]
const film = aboutPage({ kind: 'detail', params: { item: '103' } }, { itemId: '103', kind: 'movie' }, libraries)
const show = aboutPage({ kind: 'detail', params: { show: '5' } }, { kind: 'show' }, libraries)
const movies = aboutPage({ kind: 'library', params: { library: '1' } }, undefined, libraries)
const music = aboutPage({ kind: 'library', params: { library: '2' } }, undefined, libraries)
const all = (about, role, sharing) => manageEntries(about, role && { role }, sharing).flat()
const shared = { linksOn: true, limits: { features: { sharing: true } } }

test('which title or library a page is about', () => {
  assert.deepEqual(film, { page: 'title', id: '103', kind: 'movie' })
  assert.deepEqual(show, { page: 'title', id: 'show-5', kind: 'show' })
  assert.deepEqual(movies, { page: 'library', id: '1', kind: 'movies' })
  assert.equal(aboutPage({ kind: 'library', params: { library: '9' } }, undefined, libraries), null)
  assert.equal(aboutPage({ kind: 'detail', params: { person: '4' } }, { kind: 'person' }, libraries), null)
  assert.equal(aboutPage({ kind: 'detail', params: { item: '4' } }, undefined, libraries), null)
  assert.equal(aboutPage({ kind: 'home' }, undefined, libraries), null)
})

test('an administrator gets the editing entries', () => {
  assert.deepEqual(all(film, 'admin', shared), ['save', 'share', 'extras', 'edit', 'match', 'refresh', 'artwork', 'canvas', 'titlefile'])
  assert.ok(all(show, 'admin').includes('intros'))
  assert.ok(!all(show, 'admin').includes('canvas'))
  assert.deepEqual(all(movies, 'admin'), ['matches', 'libraryRefresh', 'scan', 'bulk', 'categories'])
  assert.deepEqual(all(music, 'admin'), ['matches', 'tidyMusic', 'libraryRefresh', 'scan'])
  assert.deepEqual(all(music, 'adult'), [])
})

test('music has its own editor, for administrators', () => {
  const at = (kind, itemId = '7') => aboutPage({ kind: 'detail', params: { library: '2', album: 'A' } }, { itemId, kind }, libraries)
  assert.deepEqual(at('album'), { page: 'title', id: '7', kind: 'album' })
  assert.deepEqual(all(at('album'), 'admin', shared), ['musicEdit', 'musicSongs', 'languages', 'canvas'])
  assert.deepEqual(all(at('artist'), 'admin', shared), ['musicEdit', 'musicSongs'])
  assert.deepEqual(all(at('track'), 'admin', shared), ['musicEdit', 'languages'])
  for (const role of ['adult', 'kids', 'guest', null]) assert.deepEqual(all(at('album'), role, shared), [])
  assert.equal(at('album', ''), null, 'no number, no menu')
  assert.ok(isMusic(at('artist')) && !isMusic(film) && !isMusic(music))
})

test('others only what they may', () => {
  assert.deepEqual(all(film, 'adult', shared), ['save', 'share', 'extras'])
  assert.deepEqual(all(film, 'adult'), ['save', 'extras'])
  assert.deepEqual(all(film, 'kids', shared), ['save', 'extras'])
  assert.deepEqual(all(movies, 'adult'), [])
})

test('unknown gets nothing', () => {
  for (const role of ['guest', 'robot', null]) assert.deepEqual(all(film, role, shared), [])
  assert.deepEqual(all(null, 'admin', shared), [])
})

test('an audiobook kept as an album opens as a book, an album of music does not', () => {
  const page = (library) => ({ page: { kind: 'detail', params: { library, album: 'A' } }, root: { id: 'p', type: 'Page', children: [{ id: 'header', type: 'DetailHeader' }, { id: 'tracks', type: 'TrackList', children: [{ id: 'tracks:41', type: 'TrackRow' }] }] } })
  const libraries = [{ id: 4, type: 'audiobooks' }, { id: 3, type: 'music' }]
  assert.equal(bookOf(page('4'), libraries), '/listen/41')
  assert.equal(bookOf(page('3'), libraries), null)
  assert.equal(bookOf({ ...page('4'), page: { kind: 'library', params: { library: '4' } } }, libraries), null)
})
