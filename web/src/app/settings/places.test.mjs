// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'
import { extraModuleRows, moduleAddress, offFor, redirect } from './places.ts'

const all = { games: true, sharing: true, watchParties: true, remoteControl: true, activity: true }

test('a module’s row is there only while an installed module declares it', () => {
  const entry = { module: 'games-module', menu: 'admin', id: 'gaming', label: 'Games', admin: true, run: { page: 'games-module-store' } }
  const here = [{ id: 'games-module', pages: [], menus: [entry, { ...entry, id: 'extra' }] }]
  assert.equal(moduleAddress('gaming', []), '')
  assert.equal(moduleAddress('gaming', [{ id: 'games-module', pages: [] }]), '')
  assert.equal(moduleAddress('gaming', here), '/m/games-module/games-module-store')
  assert.equal(moduleAddress('liveTv', here), '')
  assert.equal(extraModuleRows(here, 'admin').length, 1)
  assert.equal(extraModuleRows(here, 'adult').length, 0, 'an administrator’s entry is nobody else’s')
})

test('a command entry is a row without an address, and an add entry is no row', () => {
  const entry = { module: 'sample', menu: 'account', id: 'tidy', label: 'Tidy up', admin: false, run: { command: 'sample:tidy' } }
  const rows = extraModuleRows([{ id: 'sample', pages: [], menus: [entry, { ...entry, id: 'new', menu: 'add' }] }], 'adult')
  assert.deepEqual(rows.map((r) => [r.id, r.to]), [['sample.tidy', '']])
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
})
