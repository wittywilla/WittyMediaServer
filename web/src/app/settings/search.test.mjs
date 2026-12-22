// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'
import { find, plain } from './search.ts'

const line = (id, title, words = '', to = '/settings/' + id) => ({ line: { id, to, title }, group: '', words })
const all = [line('backup', 'Backup', 'restore copy'), line('playback', 'Playback', 'resume'), line('people', 'People', 'backup codes'), line('names', 'Name', '', '/settings/account#names'), line('password', 'Password', '', '/settings/account#password')]

test('a title that starts with what was typed comes before one that only holds it or is found by other words', () => {
  assert.deepEqual(find(all, 'back').map((f) => f.line.id), ['backup', 'playback', 'people'])
})
test('every typed word has to be found; accents and case do not matter', () => {
  assert.deepEqual(find(all, 'BÁCK restore').map((f) => f.line.id), ['backup'])
  assert.deepEqual(find(all, 'nothing-like-it'), [])
  assert.equal(plain('Résumé'), 'resume')
})
test('nothing typed finds nothing, and one address is listed once', () => {
  assert.deepEqual(find(all, '   '), [])
  assert.equal(find([...all, line('again', 'Backup', '', '/settings/backup')], 'backup').filter((f) => f.line.to === '/settings/backup').length, 1)
})
