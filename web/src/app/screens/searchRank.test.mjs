// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import test from 'node:test'
import { find } from '../settings/search.ts'
import { best, titleScore } from './searchRank.ts'

test('the title itself beats one that only starts like it, and a film beats a song of the same name', () => {
  const all = [{ kind: 'movie', title: 'Lanterns at Sea' }, { kind: 'track', title: 'Lantern' }, { kind: 'movie', title: 'The Lantern' }]
  assert.equal(best(all, 'lantern'), all[2])
  assert.equal(titleScore('Paper Show', 'sho pap'), 60)
  assert.equal(best(all, 'quill'), undefined)
})

test('a setting is found with one letter wrong, but only when nothing is found as typed', () => {
  const line = (title) => ({ line: { id: title, to: '/' + title, title }, group: '', words: '' })
  const all = [line('Subtitles'), line('Network')]
  assert.deepEqual(find(all, 'subtitels').map((x) => x.line.id), ['Subtitles'])
  assert.deepEqual(find(all, 'netwrok').map((x) => x.line.id), ['Network'])
  assert.deepEqual(find(all, 'zzzz'), [])
})
