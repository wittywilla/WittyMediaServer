// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Post-update setup's words and choices (docs/POST-UPDATE-SETUP.md). Run with:
//   node --experimental-strip-types --test web/src/pages/setup/postUpdateModel.test.mjs
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { canKeepOff, staleLook, STALE_LOOK, keepsData, keptOffWords, keptWords, leftWords, mainLabel, mainOf, rowWords, safeLink, stepsFor, updatable } from './postUpdateModel.ts'

const play = { id: 'wittyplay', name: 'WittyPlay', version: '0.8.2', situation: 'needs-update', offer: '0.9.0' }
const karaoke = { id: 'wittykaraoke', name: 'WittyKaraoke', version: '0.8.0', situation: 'not-ready' }
const photos = { id: 'wittyphotos', name: 'WittyPhotos', version: '0.8.1', situation: 'withdrawn', offer: '0.9.1' }
const gone = { id: 'wittyink', name: 'WittyInk', version: '0.8.0', situation: 'withdrawn' }
const offline = { id: 'wittycd', name: 'WittyCD', version: '0.8.0', situation: 'offline' }
const refused = { id: 'odd', name: 'Odd', version: '1.0.0', situation: 'refused', why: 'Its signature doesn\'t match its publisher.' }

test('each situation has the plan\'s main button', () => {
  assert.equal(mainOf(play), 'update')
  assert.equal(mainLabel(play), 'Update')
  assert.equal(mainOf(photos), 'switch')
  assert.equal(mainLabel(photos), 'Switch to 0.9.1')
  for (const c of [karaoke, gone, offline, refused]) assert.equal(mainOf(c), 'remove', c.id)
  assert.equal(updatable([play, karaoke, photos, gone]), 2)
})

test('each row says why in plain words', () => {
  assert.equal(rowWords(play), 'Made for an older version. 0.9.0 is ready for this one.')
  assert.equal(rowWords(karaoke), 'There\'s no version of WittyKaraoke for this server yet.')
  assert.equal(rowWords(photos), 'The publisher withdrew this version because of a security problem.')
  assert.equal(rowWords(offline), 'Can\'t check for updates right now.')
  assert.equal(rowWords(refused), refused.why)
  assert.equal(keepsData('WittyPlay'), 'WittyPlay\'s settings and saved data are kept. If you install it again later, it picks them up.')
})

test('Continue says how many are left', () => {
  assert.equal(leftWords(2), '2 modules still need a choice')
  assert.equal(leftWords(1), '1 module still needs a choice')
  assert.equal(leftWords(0), 'All your modules are ready for this version')
})

test("What's new is a step only with cards, and not for an admin who turned it off", () => {
  const card = { id: 'a', title: 'A', body: 'B', version: '0.9' }
  assert.deepEqual(stepsFor({ whatsNew: [card], whatsNewHidden: false }), ['modules', 'whatsnew'])
  assert.deepEqual(stepsFor({ whatsNew: [card], whatsNewHidden: true }), ['modules'])
  assert.deepEqual(stepsFor({ whatsNew: [], whatsNewHidden: false }), ['modules'])
})

test('a card only links inside the app', () => {
  assert.ok(safeLink('/settings/modules'))
  for (const l of ['https://example.com', '//example.com', 'javascript:alert(1)', '', undefined]) assert.ok(!safeLink(l), String(l))
})

test('Remove says which libraries it kept, waiting for the module', () => {
  assert.equal(keptWords('WittyEbook', ['Books']), 'Your library Books is kept. It waits for WittyEbook and carries on once WittyEbook is installed again.')
  assert.equal(keptWords('WittyEbook', ['Books', 'Manga']), 'Your libraries Books, Manga are kept. They wait for WittyEbook and carry on once WittyEbook is installed again.')
})

test('Keep it off for now is only for a module with nothing to update it to', () => {
  const m = (situation, extra = {}) => ({ id: 'x', name: 'WittyKaraoke', version: '0.8.0', situation, ...extra })
  for (const s of ['not-ready', 'offline', 'refused']) assert.ok(canKeepOff(m(s)), s)
  assert.ok(!canKeepOff(m('needs-update', { offer: '0.9.0' })), 'one with an update')
  assert.ok(!canKeepOff(m('withdrawn', { offer: '0.9.1' })), 'a withdrawn one')
  assert.ok(!canKeepOff(m('not-ready', { keptOff: true })), 'one already kept off')
  assert.equal(keptOffWords('WittyKaraoke'), 'Kept off for now. Everything else works, and WittyKaraoke is offered here again once there\'s a version for this server.')
})

test('the step looks at the catalogue again on a look older than five minutes, or none', () => {
  const now = 1_800_000_000_000
  assert.ok(staleLook(undefined, now), 'no look since the server started')
  assert.ok(staleLook(now - STALE_LOOK - 1, now), 'an old look')
  assert.ok(!staleLook(now - 60_000, now), 'a look a minute ago')
})
