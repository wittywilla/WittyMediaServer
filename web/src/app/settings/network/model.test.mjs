// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { countIn, goodPublicUrl, loosens, needsPassword, plainAwayChange, planFor, portOf, proves, whoCan, lockoutChoice } from './model.ts'

const home = { enabled: false, method: '', publicUrl: '', trustedProxies: '', httpsMode: 'off', portMapping: false }

test('who can connect follows the settings, the careful way when no way is chosen', () => {
  assert.equal(whoCan(home, false), 'home')
  assert.equal(whoCan({ ...home, enabled: true, method: 'netbird' }, false), 'private')
  assert.equal(whoCan({ ...home, enabled: true, method: 'vps' }, false), 'internet')
  assert.equal(whoCan({ ...home, enabled: true, httpsMode: 'acme' }, false), 'internet')
  assert.equal(whoCan(home, true), 'private')
})

test('letting the internet in is always asked first', () => {
  for (const s of [home, { ...home, enabled: true, method: 'tailscale' }]) {
    assert.deepEqual(planFor('internet', s, false, false).asks, ['opensInternet'])
  }
})

test('leaving home-only with a way in left from before is asked first', () => {
  assert.deepEqual(planFor('private', { ...home, trustedProxies: '127.0.0.1' }, false, false).asks, ['opensInternet'])
  assert.deepEqual(planFor('private', { ...home, allowPlainAway: true }, false, false).asks, ['opensInternet'])
  assert.deepEqual(planFor('private', home, false, false).asks, [])
})

test('closing the port, or cutting yourself off, is asked first', () => {
  const open = { ...home, enabled: true, method: 'router', httpsMode: 'acme', portMapping: true }
  assert.deepEqual(planFor('private', open, false, false), { change: { enabled: true, method: 'tailscale', httpsMode: 'off', portMapping: false }, asks: ['closesHttps'] })
  assert.deepEqual(planFor('home', open, false, true).asks, ['cutsYou'])
  assert.equal(planFor('home', open, true, false), null)
  assert.equal(planFor('internet', open, false, false), null)
})

test('unencrypted from away is refused without the tick', () => {
  assert.equal(plainAwayChange(true, false), null)
  assert.deepEqual(plainAwayChange(true, true), { allowPlainAway: true, acceptPlainAway: true })
  assert.deepEqual(plainAwayChange(false, false), { allowPlainAway: false })
})

test('ports, addresses and counts', () => {
  assert.equal(portOf(''), 0)
  assert.equal(portOf('65536'), undefined)
  assert.equal(portOf('44x'), undefined)
  assert.ok(goodPublicUrl('https://media.example.com'))
  assert.ok(!goodPublicUrl('http://media.example.com'))
  assert.equal(countIn('9', 10, 20), undefined)
  assert.equal(countIn('10', 10, 20), 10)
})

test('only a hit from outside proves the way in', () => {
  assert.ok(!proves(undefined))
  assert.ok(!proves({ proof: false }))
  assert.ok(proves({ proof: true }))
})

test('loosening sign-in is asked first, and an administrator’s device takes the password', () => {
  assert.ok(loosens('profilesAway', true))
  assert.ok(!loosens('profilesAway', false))
  assert.ok(loosens('pairingPin', false))
  assert.ok(!loosens('signInScreen', 'names'))
  assert.ok(needsPassword('admin', ''))
  assert.ok(!needsPassword('admin', 'a-kid'))
  assert.ok(!needsPassword('adult', ''))
})

test('one lockout is let go by name or by address, never both, and one with neither not at all', () => {
  assert.deepEqual(lockoutChoice({ name: 'a', address: '192.0.2.1' }), { name: 'a' })
  assert.deepEqual(lockoutChoice({ address: '192.0.2.1' }), { address: '192.0.2.1' })
  assert.equal(lockoutChoice({}), null)
})
