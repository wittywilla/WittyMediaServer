// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'
import { moduleAddress, offFor, redirect } from './places.ts'

const all = { games: true, sharing: true, watchParties: true, remoteControl: true }

test('a module’s row leads nowhere without the module', () => {
  assert.equal(moduleAddress('liveTv', []), '')
  assert.equal(moduleAddress('liveTv', [{ id: 'wittytuner', pages: [] }]), '/settings/module-settings/wittytuner#liveTv')
  assert.equal(moduleAddress('controllers', [{ id: 'wittyplay', pages: ['controllers'] }]), '/m/wittyplay/controllers')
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
