// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { newestOn, outcome, planDefault, planModule, published, risky } from './channelModel.ts'
import { CHANNELS, offeredBy, pick } from './list.ts'

const module = (name, newest = {}, more = {}) => ({
  id: name, name, version: '2.0.0', shown: '2.0.0', follows: 'stable',
  newest: CHANNELS.map((channel) => ({ channel, inProgress: channel === 'nightly' || channel === 'testing', ...newest[channel] })), ...more,
})

test('there are five channels, always in the same order', () => {
  assert.deepEqual([...CHANNELS], ['nightly', 'testing', 'alpha', 'beta', 'stable'])
  assert.deepEqual(CHANNELS.filter(risky), ['nightly', 'testing', 'alpha'])
})

test('a channel offers its own builds and steadier ones, but builds in progress only their own', () => {
  assert.deepEqual(offeredBy('nightly'), ['nightly'])
  assert.deepEqual(offeredBy('testing'), ['testing'])
  assert.deepEqual(offeredBy('alpha'), ['alpha', 'beta', 'stable'])
  assert.deepEqual(offeredBy('stable'), ['stable'])
})

test('the version offered is on the channel', () => {
  const v = (version, channel) => ({ version, channel, warnings: [] })
  const offer = { versions: [v('4', 'nightly'), v('3', 'alpha'), v('2', 'stable')] }
  assert.equal(pick(offer, 'stable').version, '2')
  assert.equal(pick(offer, 'beta').version, '2')
  assert.equal(pick(offer, 'alpha').version, '3')
  assert.equal(pick(offer, 'testing'), undefined)
  assert.equal(pick({ versions: [{ version: '1', warnings: [] }] }, 'stable').version, '1')
})

test('a choice moves a module, or says it stays', () => {
  const m = module('Atlas', { beta: { version: '1.5.0', installs: { channel: 'stable', version: '1.6.0', shown: '1.6.0', older: true } }, alpha: { version: '2.0.0' } })
  assert.deepEqual(outcome(m, 'beta'), { kind: 'moves', name: 'Atlas', from: '2.0.0', to: '1.6.0', older: true, from_channel: 'stable' })
  assert.deepEqual(outcome(m, 'alpha'), { kind: 'stays', name: 'Atlas', from: '2.0.0' })
  assert.deepEqual(outcome(m, 'nightly'), { kind: 'nothing-published', name: 'Atlas', from: '2.0.0' })
  assert.equal(newestOn(m, 'alpha').version, '2.0.0')
})

test('a confirmation says when a build is older or the channel is risky', () => {
  const m = module('Atlas', { testing: { version: 't1', installs: { channel: 'testing', version: 't1', shown: 'Testing 1' } } })
  assert.deepEqual([planModule(m, 'testing', 'stable').risky, planModule(m, 'testing', 'stable').older], [true, false])
  assert.equal(planModule(m, undefined, 'stable').channel, 'stable')
})

test('the server’s channel moves only the modules that follow it', () => {
  const all = { default: 'stable', modules: [module('A'), module('B', {}, { channel: 'beta' }), module('C')] }
  const p = planDefault(all, 'alpha')
  assert.deepEqual(p.outcomes.map((o) => o.name), ['A', 'C'])
  assert.equal(p.own, 1)
})

test('a channel nothing is published on has no date', () => {
  const all = [module('A', { beta: { version: '1', publishedAt: '2026-01-02' } }), module('B', { beta: { version: '1', publishedAt: '2026-03-01' } })]
  assert.deepEqual(published(all, 'beta'), { count: 2, latest: '2026-03-01' })
  assert.deepEqual(published(all, 'nightly'), { count: 0, latest: undefined })
})
