// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'
import { keptInside, ownerOf, pageAt, placeOf, settingsAddress } from './inside.ts'
import { inMainMenu } from './mainMenu.ts'

const entry = (module, menu, run) => ({ module, menu, run })
const menus = [
  entry('echo', 'admin', { page: 'echo' }),
  entry('pong', 'account', { page: 'pong' }),
  entry('pong', 'admin', { page: 'pong-admin' }),
  entry('pong', 'add', { page: 'pong-add' }),
]

test('an entry of the account or admin menu is a place inside Settings', () => {
  assert.equal(placeOf(menus[0]), '/settings/m/echo')
  assert.equal(placeOf(menus[3]), '/m/pong/pong-add')
  assert.equal(placeOf(entry('echo', 'admin', { view: 'tool' })), '/settings/v/echo/tool')
  // No module sends anyone to another's page.
  assert.equal(placeOf(entry('echo', 'admin', { page: 'pong' })), '/m/echo/pong')
  assert.equal(placeOf(entry('echo', 'admin', { command: 'echo:go' })), '')
})

test('a page belongs to the entry with the longest name it begins with', () => {
  assert.equal(ownerOf('echo', menus, 'admin'), 'echo')
  assert.equal(ownerOf('echo-add', menus, 'admin'), 'echo')
  assert.equal(ownerOf('pong-admin', menus, 'admin'), 'pong-admin')
  assert.equal(ownerOf('pong-add', menus, 'admin'), '')
  assert.equal(ownerOf('echoes', menus, 'admin'), '')
  assert.equal(ownerOf('admin/after-update', [], 'admin'), 'admin/after-update')
  assert.equal(ownerOf('admin/after-update', [], 'adult'), '')
})

test('its address says the row it is under', () => {
  assert.equal(settingsAddress('echo', 'echo'), '/settings/m/echo')
  assert.equal(settingsAddress('echo-add', 'echo', '?x=1'), '/settings/m/echo/echo-add?x=1')
  assert.deepEqual(pageAt('/settings/m/echo/echo-add'), { root: 'echo', page: 'echo-add' })
  assert.deepEqual(pageAt('/settings/m/admin%2Fafter-update'), { root: 'admin/after-update', page: 'admin/after-update' })
  assert.equal(pageAt('/settings/m/..'), null)
  assert.equal(pageAt('/settings/general'), null)
})

test('going on from a page inside Settings stays inside', () => {
  assert.equal(keptInside('/page/echo-add?x=1', '/settings/m/echo'), '/settings/m/echo/echo-add?x=1')
  assert.equal(keptInside('/page/echo', '/settings/m/echo/echo-add'), '/settings/m/echo')
  assert.equal(keptInside('/page/pong-options', '/settings/m/pong-admin'), '/settings/m/pong-admin/pong-options')
  // The module's main page and another module's stay where they are.
  assert.equal(keptInside('/page/pong', '/settings/m/pong-admin'), '/page/pong')
  assert.equal(keptInside('/page/other', '/settings/m/echo'), '/page/other')
  assert.equal(keptInside('/library/3', '/settings/m/echo'), '/library/3')
  assert.equal(keptInside('/page/echo-add', '/page/echo'), '/page/echo-add')
})

test('a page the main menu leads to is the main menu’s', () => {
  const main = [{ route: '/' }, { route: '/page/echo', page: 'echo' }, { route: '/page/pong?x=1' }]
  assert.equal(inMainMenu(main, 'echo'), true)
  assert.equal(inMainMenu(main, 'pong'), true)
  assert.equal(inMainMenu(main, 'pong-admin'), false)
})
