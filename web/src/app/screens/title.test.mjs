// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { addedButtons, episodeRoute, nextEpisode, plainId, webAddress } from './title.ts'

const play = [{ id: 'play', action: { type: 'play', item: '7' } }]

test('nothing is offered to whoever is not known to be allowed', () => {
  assert.deepEqual(addedButtons('movie', play, {}), { plays: '7', playOn: false, party: false })
})

test('what the header offers already is not offered twice', () => {
  const both = [...play, { id: 'playOn', action: { type: 'native', screen: 'playOn' } }, { id: 'watchParty', action: { type: 'native', screen: 'watchParty' } }]
  assert.deepEqual(addedButtons('episode', both, { playOn: true, party: true }), { plays: '7', playOn: false, party: false })
})

test('nothing without something to play, or for a book', () => {
  assert.equal(addedButtons('movie', [], { playOn: true, party: true }).party, false)
  assert.equal(addedButtons('book', play, { playOn: true, party: true }).playOn, false)
  assert.equal(addedButtons('album', play, { playOn: true, party: true }).party, false)
})

test('ids and addresses', () => {
  assert.equal(plainId('show-5'), '5')
  assert.equal(plainId('x'), '')
  assert.equal(webAddress('javascript:alert(1)'), '')
})

test('a series disc goes on with the episode left part way, else the one after the last seen', () => {
  const e = (episode, watched, positionMs = 0) => ({ title: episode + 1, episode, watched, positionMs })
  assert.equal(nextEpisode([e(1, true), e(2, false), e(3, false, 90000)]).episode, 3)
  assert.equal(nextEpisode([e(1, false), e(2, true), e(3, false)]).episode, 3)
  assert.equal(nextEpisode([e(1, false), e(2, true)]).episode, 1)
  assert.equal(nextEpisode([e(1, true)]), undefined)
  assert.equal(episodeRoute('/play/disc/wittydvd/7?mode=title', 3, 90500), '/play/disc/wittydvd/7?ttn=3&t=90')
  assert.equal(episodeRoute('/play/disc/wittydvd/7', 3, 0), '/play/disc/wittydvd/7?ttn=3')
})
