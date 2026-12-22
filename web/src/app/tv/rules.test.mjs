// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { TV_LEVELS } from '../../sdui/tvLevels.ts'
import { addressFor, backFrom, beside, findSpot, fits, keyOf, partLevel, screenFor, tabAt, tabsOf } from './rules.ts'

test('an address fits a pattern part by part, and a star takes the rest or nothing', () => {
  assert.ok(fits('/settings/modules/*', '/settings/modules'))
  assert.ok(fits('/settings/modules/*', '/settings/modules/a/b'))
  assert.ok(fits('/markers/:item', '/markers/12'))
  assert.ok(!fits('/markers/:item', '/markers'))
  assert.ok(!fits('/markers/:item', '/markers/12/more'))
  assert.ok(!fits('/settings/backup', '/settings/backups'))
})

test('editors are for a computer, some pages are shown only, and everything else is whole', () => {
  assert.equal(screenFor('/settings/libraries')?.level, 'desktopOnly')
  assert.equal(screenFor('/settings/libraries/?a=1#b')?.level, 'desktopOnly')
  assert.equal(screenFor('/manage/library/3')?.level, 'desktopOnly')
  assert.equal(screenFor('/settings/playback')?.level, 'view')
  for (const path of ['/', '/search', '/item/4', '/settings', '/settings/language']) assert.equal(screenFor(path), null, path)
})

test('a page this app names differently has the level of its row in the table', () => {
  assert.equal(screenFor('/settings/people')?.id, 'settings.users')
  assert.equal(screenFor('/settings/port')?.id, 'settings.network')
  assert.equal(screenFor('/settings/restore')?.id, 'settings.backup')
})

test('the table is whole: known levels, a title each, no address twice, and its words can be translated', () => {
  const words = readFileSync(new URL('./words.ts', import.meta.url), 'utf8')
  assert.ok(TV_LEVELS.screens.length >= 26 && TV_LEVELS.parts.length >= 17)
  assert.equal(new Set(TV_LEVELS.screens.map((s) => s.path)).size, TV_LEVELS.screens.length)
  for (const row of [...TV_LEVELS.screens, ...TV_LEVELS.parts]) assert.ok(['full', 'view', 'desktopOnly'].includes(row.level) && row.title, row.id)
  for (const text of [TV_LEVELS.note, TV_LEVELS.noteDesktop, ...[...TV_LEVELS.screens, ...TV_LEVELS.parts].map((r) => r.title)]) {
    assert.ok(words.includes(JSON.stringify(text)), `${text} isn't in words.ts`)
  }
  assert.equal(partLevel('appearance.brand'), 'desktopOnly')
  assert.equal(partLevel('something.else'), 'full')
})

test('the address given for a phone is one a phone can open', () => {
  assert.equal(addressFor('http://localhost:4000', '/settings/backup', ['http://192.168.1.5:4000']), 'http://192.168.1.5:4000/settings/backup')
  assert.equal(addressFor('http://127.0.0.1:4000', 'x', []), 'http://127.0.0.1:4000/x')
  assert.equal(addressFor('http://10.0.0.2:4000', '/search?q=kite&client=tv&tv=1', []), 'http://10.0.0.2:4000/search?q=kite')
  assert.equal(addressFor('https://media.example/', '/you', ['http://192.168.1.5:4000']), 'https://media.example/you')
})

const items = [{ id: 'home', route: '/' }, { id: 'all', route: '/libraries' }, { id: 'search', route: '/search' }, { id: 'more', route: '' }, { id: 'out', route: '/sign-out' }]
const tabs = tabsOf(items)

test('the menu\'s places are its tabs, and the shoulder buttons step between them without wrapping', () => {
  assert.deepEqual(tabs.map((t) => t.id), ['home', 'all', 'search'])
  assert.equal(tabAt(tabs, '/libraries/')?.id, 'all')
  assert.equal(tabAt(tabs, '/')?.id, 'home')
  assert.equal(tabAt(tabs, '/item/3'), null)
  assert.equal(beside(tabs, tabs[0], 1)?.id, 'all')
  assert.equal(beside(tabs, tabs[0], -1), null)
  assert.equal(beside(tabs, tabs[2], 1), null)
})

test('Back closes a list, then goes back, up to the menu, to the first tab, and out', () => {
  const first = tabs[0]
  assert.equal(backFrom({ list: true, tab: tabs[1], inMenu: true, first }), 'close')
  assert.equal(backFrom({ list: false, tab: null, inMenu: false, first }), 'history')
  assert.equal(backFrom({ list: false, tab: tabs[1], inMenu: false, first }), 'menu')
  assert.equal(backFrom({ list: false, tab: tabs[1], inMenu: true, first }), 'first')
  assert.equal(backFrom({ list: false, tab: first, inMenu: true, first }), 'leave')
})

test('every remote\'s Back is Back, and Backspace only when nothing is being typed', () => {
  for (const e of [{ key: 'Escape' }, { key: 'GoBack' }, { key: 'BrowserBack' }, { key: 'Unidentified', keyCode: 461 }, { key: '', keyCode: 10009 }]) assert.equal(keyOf(e, true), 'back')
  assert.equal(keyOf({ key: 'Backspace' }, false), 'back')
  assert.equal(keyOf({ key: 'Backspace' }, true), null)
  assert.equal(keyOf({ key: 'PageUp' }, false), 'before')
  assert.equal(keyOf({ key: 'PageDown' }, false), 'after')
  assert.equal(keyOf({ key: 'PageDown' }, true), null)
  assert.equal(keyOf({ key: 'a' }, false), null)
})

test('focus goes back to the control that says the same, the one nearest its old place', () => {
  assert.equal(findSpot(['a', 'b', 'a', 'c'], { sig: 'a', at: 3 }), 2)
  assert.equal(findSpot(['a', 'b'], { sig: 'b', at: 9 }), 1)
  assert.equal(findSpot(['a'], { sig: 'z', at: 0 }), -1)
})

test('a page only the server\'s own table lists has its level too', () => {
  assert.equal(screenFor('/tv/channels')?.level, 'view')
  assert.equal(screenFor('/tv/channels/3')?.level, 'desktopOnly')
  assert.equal(screenFor('/design')?.level, 'desktopOnly')
})
