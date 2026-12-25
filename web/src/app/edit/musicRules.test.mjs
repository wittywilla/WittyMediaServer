// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { EMPTY, empty, leaveAlone, movedTo, musicAddress, musicEdit, musicKindOf, musicProblem, nothingToSave, putBack, shown, typeIn } from './musicRules.ts'

const year = { name: 'year', value: '1999', mixed: false, yours: true, original: '1998' }
const album = { name: 'album', value: '', mixed: true, yours: false }
const fields = [year, album]
const send = (d) => musicEdit(['1', '2'], fields, d)

test('only what changed is sent', () => {
  assert.deepEqual(send(EMPTY), { ids: ['1', '2'] })
  assert.ok(nothingToSave(send(EMPTY)))
  assert.deepEqual(send(typeIn(EMPTY, 'year', ' 2001 ')).set, [{ name: 'year', value: '2001' }])
  assert.ok(nothingToSave(send(typeIn(EMPTY, 'year', '1999'))), 'typed as it was')
  assert.deepEqual(send({ ...EMPTY, picture: 'cache:a.jpg' }).set, [{ name: 'picture', value: 'cache:a.jpg' }])
})

test('a mixed field stays mixed until something is typed, or it is emptied on purpose', () => {
  assert.deepEqual(shown(album, EMPTY), { value: '', mixed: true, changed: false })
  assert.ok(nothingToSave(send(typeIn(typeIn(EMPTY, 'album', 'A'), 'album', ''))))
  assert.deepEqual(send(empty(EMPTY, 'album')).set, [{ name: 'album', value: '' }])
  assert.deepEqual(send(typeIn(empty(EMPTY, 'album'), 'album', 'Dawn')).set, [{ name: 'album', value: 'Dawn' }])
  assert.deepEqual(send(typeIn(EMPTY, 'year', '')).set, [{ name: 'year', value: '' }], 'a field they share is emptied by emptying it')
})

test('putting back, and changing one’s mind', () => {
  const d = putBack(typeIn(EMPTY, 'year', '2001'), 'year')
  assert.deepEqual(send(d), { ids: ['1', '2'], revert: ['year'] })
  assert.equal(shown(year, d).value, '1998')
  assert.ok(nothingToSave(send(leaveAlone(d, 'year'))))
  assert.deepEqual(send(putBack({ ...EMPTY, picture: 'cache:a.jpg' }, 'picture')), { ids: ['1', '2'], revert: ['picture'] })
})

test('what is wrong as typed', () => {
  assert.equal(musicProblem('title', '  '), 'name')
  assert.equal(musicProblem('year', '99'), 'year')
  assert.equal(musicProblem('track', '1a'), 'number')
  for (const [name, value] of [['year', ''], ['year', '1987'], ['track', '12'], ['disc', ''], ['album', ''], ['artist', 'A; B']]) assert.equal(musicProblem(name, value), null)
})

test('a renamed album or artist has another address', () => {
  const at = { batch: 'b', songs: 2, libraryId: '4', id: '9', artist: 'Tin & Co', album: 'Haven' }
  assert.equal(musicAddress('album', at), '/album/4?artist=Tin+%26+Co&album=Haven')
  assert.equal(musicAddress('artist', at), '/artist/4?name=Tin+%26+Co')
  const page = (pathname, search) => ({ pathname, search })
  assert.equal(movedTo('album', at, page('/album/4', '?artist=Tin%20%26%20Co&album=Harbour')), musicAddress('album', at))
  assert.equal(movedTo('album', at, page('/album/4', '?album=Haven&artist=Tin%20%26%20Co')), null)
  assert.equal(movedTo('artist', at, page('/artist/4', '?name=Tin')), musicAddress('artist', at))
  assert.equal(movedTo('album', at, page('/library/4', '')), null, 'edited from elsewhere')
  assert.equal(movedTo('song', at, page('/album/4', '?album=Harbour')), null)
})

test('which pages are about music', () => {
  assert.deepEqual(['track', 'album', 'artist', 'playlist', 'movie'].map(musicKindOf), ['song', 'album', 'artist', null, null])
})
