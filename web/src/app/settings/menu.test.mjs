// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'
import { holds, isOpen, menuFor, ownSlug } from './menu.ts'
import { SETTINGS_MENU } from '../../sdui/settingsMenu.ts'

const menu = [
  { id: 'a', key: 'a', title: 'A', rows: [
    { id: 'one', key: '', title: 'One', icon: '', tint: '', path: '/settings/one' },
    { id: 'admins', key: '', title: 'Admins', icon: '', tint: '', path: '/settings/two', when: ['admin'] },
    { id: 'tvs', key: '', title: 'TVs', icon: '', tint: '', path: '/settings/one', when: ['tv'] },
    { id: 'again', key: '', title: 'One again', icon: '', tint: '', path: '/settings/one' },
    { id: 'nowhere', key: '', title: 'Nowhere', icon: '', tint: '', path: '/settings/none' },
  ] },
  { id: 'b', key: 'b', title: 'B', rows: [{ id: 'games', key: '', title: 'Games', icon: '', tint: '', path: '/settings/games', when: ['games', 'notOff:games'] }] },
]
const where = (row) => (row.path === '/settings/none' ? '' : row.path)

test('a row shows when every condition holds and the app can open it, once for each address; an empty group is left out', () => {
  assert.deepEqual(menuFor({ role: 'kids' }, where, menu).map((g) => [g.group.id, g.rows.map((r) => r.row.id)]), [['a', ['one']]])
  assert.deepEqual(menuFor({ role: 'admin', has: ['games'] }, where, menu).map((g) => g.rows.map((r) => r.row.id)), [['one', 'admins'], ['games']])
  assert.deepEqual(menuFor({ role: 'admin', has: ['games'], off: ['games'] }, where, menu).length, 1, 'a feature turned off hides its rows')
})

test('conditions: who it is, what kind of device, and what is there', () => {
  assert.equal(holds('adult', { role: 'admin' }), true)
  assert.equal(holds('adult', { role: 'guest' }), false)
  assert.equal(holds('notTv', { role: 'kids' }), true)
  assert.equal(holds('app', { role: 'admin' }), false)
  assert.equal(holds('something-new', { role: 'admin' }), false, 'a condition this app doesn’t know hides the row')
})

test('a row opens the app’s own page by its name, else by its address', () => {
  const slugs = new Set(['quality', 'account'])
  assert.equal(ownSlug({ id: 'password', path: '/settings/users#your-account' }, { password: 'account' }, slugs), 'account')
  assert.equal(ownSlug({ id: 'quality', path: '/settings/quality' }, {}, slugs), 'quality')
  assert.equal(ownSlug({ id: 'x', path: '/settings/unknown' }, {}, slugs), '')
  assert.equal(ownSlug({ id: 'x', path: '/pair' }, {}, slugs), '')
})

test('of rows that share a page, the one whose part is in the address is open, else the first', () => {
  const all = ['/settings/account#names', '/settings/account#password', '/settings/quality']
  assert.equal(isOpen(all[0], '/settings/account', '', all), true)
  assert.equal(isOpen(all[1], '/settings/account', '', all), false)
  assert.equal(isOpen(all[1], '/settings/account', '#password', all), true)
  assert.equal(isOpen('/settings/mods', '/settings/mods/one', '', ['/settings', '/settings/mods']), true, 'a page under it')
  assert.equal(isOpen('/settings', '/settings/mods/one', '', ['/settings', '/settings/mods']), false)
  assert.equal(isOpen(all[0], '/settings/account', '#password', all), false)
  assert.equal(isOpen(all[2], '/settings/quality', '', all), true)
  assert.equal(isOpen(all[2], '/settings/account', '', all), false)
})

test('the SDK’s menu has rows, each with words and somewhere to go or a screen of an app’s own', () => {
  const rows = SETTINGS_MENU.flatMap((g) => g.rows)
  assert.ok(rows.length > 40)
  for (const r of rows) assert.ok(r.title && (r.path || r.native), r.id)
  assert.equal(new Set(rows.map((r) => r.id)).size, rows.length, 'row names are unique')
})
