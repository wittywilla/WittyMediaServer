// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { heldKey, hostReducer, idle } from './state.ts'

const disc = { kind: 'disc', id: 'm/a', route: '/play/disc/m/a', to: '/play/disc/m/a?x=1' }
const other = { kind: 'disc', id: 'm/b', route: '/play/disc/m/b', to: '/play/disc/m/b' }
const run = (state, ...actions) => actions.reduce(hostReducer, state)

test('nothing is held to begin with', () => {
  assert.deepEqual(idle('/'), { held: null, path: '/', docked: false })
})

test('registering on the player\'s own page holds it full screen', () => {
  const s = run(idle(disc.route), { type: 'register', held: disc, path: disc.route })
  assert.deepEqual(s, { held: disc, path: disc.route, docked: false })
})

test('leaving the player\'s route docks it, coming back undocks it', () => {
  let s = run(idle(disc.route), { type: 'register', held: disc, path: disc.route })
  s = run(s, { type: 'route', path: '/' })
  assert.equal(s.docked, true)
  assert.equal(s.held, disc)
  s = run(s, { type: 'route', path: '/settings' })
  assert.equal(s.docked, true)
  s = run(s, { type: 'route', path: disc.route })
  assert.equal(s.docked, false)
})

test('a route change with nothing held changes nothing but the path', () => {
  assert.deepEqual(run(idle('/'), { type: 'route', path: '/settings' }), { held: null, path: '/settings', docked: false })
})

test('expand undocks and heads for the player\'s route', () => {
  const s = run(idle(disc.route), { type: 'register', held: disc, path: disc.route }, { type: 'route', path: '/' }, { type: 'expand' })
  assert.equal(s.docked, false)
  assert.equal(s.path, disc.route)
  assert.equal(s.held, disc)
})

test('expand when not docked does nothing', () => {
  const s = run(idle(disc.route), { type: 'register', held: disc, path: disc.route })
  assert.equal(hostReducer(s, { type: 'expand' }), s)
})

test('close lets go of the player, docked or not', () => {
  const full = run(idle(disc.route), { type: 'register', held: disc, path: disc.route }, { type: 'close' })
  assert.equal(full.held, null)
  assert.equal(full.docked, false)
  const docked = run(idle('/'), { type: 'register', held: disc, path: '/' }, { type: 'close' })
  assert.equal(docked.held, null)
  assert.equal(docked.docked, false)
})

test('registering another item replaces the one held', () => {
  const s = run(idle('/'), { type: 'register', held: disc, path: '/' }, { type: 'register', held: other, path: other.route })
  assert.equal(s.held, other)
  assert.equal(s.docked, false)
  assert.notEqual(heldKey(disc), heldKey(other))
})

test('registering the same player again keeps the state and the key', () => {
  const a = run(idle(disc.route), { type: 'register', held: disc, path: disc.route })
  const b = hostReducer(a, { type: 'register', held: { ...disc }, path: disc.route })
  assert.equal(b, a)
  assert.equal(heldKey(disc), heldKey({ ...disc }))
})

test('the kind is kept as the player is docked and expanded', () => {
  const s = run(idle(disc.route), { type: 'register', held: disc, path: disc.route }, { type: 'route', path: '/' }, { type: 'expand' }, { type: 'route', path: '/x' })
  assert.equal(s.held.kind, 'disc')
  assert.equal(heldKey(s.held), 'disc:m/a')
})

test('the same id of another kind is another player', () => {
  assert.notEqual(heldKey({ ...disc, kind: 'video' }), heldKey(disc))
})

test('a player that gave its title over goes with the page, unless the new page’s own took its place', () => {
  const film = { kind: 'media', id: '7', route: '/play/7', to: '/play/7' }
  const at = run(idle(film.route), { type: 'register', held: film, path: film.route })
  assert.equal(hostReducer(at, { type: 'route', path: disc.route, drop: heldKey(film) }).held, null)
  const taken = run(at, { type: 'register', held: disc, path: disc.route }, { type: 'route', path: disc.route, drop: heldKey(film) })
  assert.equal(taken.held, disc)
  assert.equal(taken.docked, false)
})
