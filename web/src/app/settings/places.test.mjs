// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'
import { MOVED, moduleAddress, moduleAt, moduleLinks, moduleRows, offFor, redirect } from './places.ts'
import { SETTINGS_MENU } from '../../sdui/settingsMenu.ts'

const all = { games: true, sharing: true, watchParties: true, remoteControl: true, activity: true }

const here = (over) => ({ id: 'games-module', name: 'Games', summary: '', version: '1', pages: [], menus: [], sets: [], ...over })
const entry = { module: 'games-module', menu: 'admin', id: 'gaming', label: 'Consoles', admin: true, run: { page: 'games-module-store' } }

test('a module has a row only while it has settings or pages', () => {
  assert.deepEqual(moduleRows([here()], 'admin'), [])
  assert.equal(moduleRows([here({ sets: ['Folder'] })], 'admin').length, 1)
  assert.equal(moduleRows([here({ menus: [entry] })], 'admin').length, 1)
  assert.equal(moduleRows([here({ menus: [{ ...entry, menu: 'add' }] })], 'admin').length, 0)
  assert.equal(moduleRows([here({ menus: [entry] })], 'adult').length, 0, 'an administrator’s entry is nobody else’s')
})

test('a module’s pages and commands, and whose page an address is', () => {
  const tidy = { ...entry, id: 'tidy', menu: 'account', admin: false, run: { command: 'games-module:tidy' } }
  const m = here({ menus: [entry, tidy, { ...entry, module: 'other' }], pages: [{ name: 'shelf', title: 'Shelf' }] })
  assert.deepEqual(moduleLinks(m, 'admin').map((l) => l.to), ['/settings/m/games-module-store', '', '/settings/v/games-module/shelf'])
  assert.deepEqual(moduleLinks(m, 'adult').map((l) => l.title), ['Consoles'])
  assert.deepEqual(moduleLinks(here({ menus: [{ ...entry, id: 'games' }] }), 'admin', ['games']), [])
  assert.equal(moduleAt('/settings/m/games-module-store/games-module-add', [m], 'admin'), 'games-module')
  assert.equal(moduleAt('/settings/modules/games-module', [m], 'adult'), 'games-module')
  assert.equal(moduleAt('/settings/modules', [m], 'admin'), '')
  assert.equal(moduleAddress('gaming', [m]), '/settings/m/games-module-store')
  assert.equal(moduleAddress('channels', [m]), '')
})

test('a feature turned off for someone hides its rows', () => {
  assert.deepEqual(offFor('kids', { ...all, games: false, remoteControl: false }, true), ['games', 'remoteControl'])
  assert.deepEqual(offFor('adult', all, false), ['sharing'])
  assert.deepEqual(offFor('admin', all, false), [], 'an administrator can still turn links on again')
})

test('old addresses, and never out of this site', () => {
  assert.equal(redirect('users', '', 'kids', []), '/settings/account')
  assert.equal(redirect('users', '', 'adult', []), '/settings/people')
  assert.equal(redirect('nothing', '', 'guest', []), '/settings/account')
  assert.equal(redirect('open/pair', '', 'adult', []), '/pair')
  assert.equal(redirect('open//elsewhere.test', '', 'adult', []), '/settings')
  assert.equal(redirect('channels', '', 'admin', undefined), undefined)
  assert.equal(redirect('channels', '', 'admin', []), '/settings/modules')
  assert.equal(redirect('module-settings/sample', '', 'adult', []), '/settings/modules/sample')
  assert.equal(redirect('module-settings', '', 'admin', []), '/settings/modules')
  assert.equal(redirect('module-settings', '', 'kids', []), '/settings')
})

test('name and logo has a page of its own, where the menu’s row leads', () => {
  const rows = SETTINGS_MENU.flatMap((g) => g.rows)
  assert.equal(MOVED[rows.find((r) => r.id === 'nameAndLogo').path], '/settings/name-and-logo')
})
