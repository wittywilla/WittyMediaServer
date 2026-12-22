// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { again, categoriesOf, hasUpdate, items, mainOffer, matching, NO_FILTER, notes, pick, risks } from './list.ts'

const version = (v, more = {}) => ({ version: v, status: 'stable', publishedAt: '', capabilities: [], warnings: [], ...more })
const offer = (id, store, more = {}) => ({ id, store, name: id.toUpperCase(), summary: 'Does things', categories: ['tools'], repo: '', fingerprint: '', otherMaker: false, versions: [version('1.0.0')], ...more })
const here = (id) => ({ id, name: id.toUpperCase(), version: '1.0.0', summary: 'Does things', enabled: true, asks: [], grants: [] })
const managed = (id, more = {}) => ({ id, pinned: false, autoUpdate: false, accepted: [], needsUpdate: false, failed: [], ...more })
const store = (id, official = false) => ({ id, name: id, url: '', official, private: false, enabled: true, fingerprint: '' })

test('installed and offered modules make one list, and the official store speaks first', () => {
  const all = items([here('b')], { modules: [offer('a', 'other', { name: 'Copy' }), offer('a', 'official', { name: 'Atlas' }), offer('b', 'official')], installed: [managed('b')], stores: [store('other'), store('official', true)] })
  assert.deepEqual(all.map((i) => [i.name, !!i.here, i.offers.map((o) => o.store)]), [['Atlas', false, ['official', 'other']], ['B', true, ['official']]])
  assert.deepEqual(all[1].categories, ['tools'])
})

test('updates come from the store a module was installed from', () => {
  const [item] = items([here('a')], { modules: [offer('a', 'official', { otherMaker: true }), offer('a', 'mine')], installed: [managed('a', { store: 'mine' })], stores: [store('official', true), store('mine')] })
  assert.equal(mainOffer(item).store, 'mine')
  assert.equal(mainOffer({ ...item, managed: managed('a') }).store, 'mine')
})

test('the version offered is the newest with nothing to accept, else the newest that can be had', () => {
  const warn = { warnings: [{ risk: 'unfinished', detail: '' }] }
  assert.equal(pick(offer('a', 's', { versions: [version('3.0.0', { refused: 'no-build' }), version('2.0.0', warn), version('1.0.0')] })).version, '1.0.0')
  assert.equal(pick(offer('a', 's', { versions: [version('3.0.0', { refused: 'no-build' }), version('2.0.0', warn)] })).version, '2.0.0')
  assert.equal(pick(offer('a', 's', { versions: [version('3.0.0', { refused: 'no-build' })] })), undefined)
})

test('installing again takes the version that is there, and never another maker\'s', () => {
  const both = [version('2.0.0'), version('1.0.0')]
  const item = (offers, more = {}) => items([here('a')], { modules: offers, installed: [managed('a', more)], stores: [store('official', true), store('mine')] })[0]
  const got = again(item([offer('a', 'official', { versions: both }), offer('a', 'mine', { versions: both })], { store: 'mine' }))
  assert.deepEqual([got.offer.store, got.version.version], ['mine', '1.0.0'])
  assert.equal(again(item([offer('a', 'official', { versions: [version('2.0.0')] })])).version.version, '2.0.0')
  assert.equal(again(item([offer('a', 'official', { otherMaker: true, versions: both })])), undefined)
  assert.equal(again(item([])), undefined)
})

test('a pinned module has no update, but one that waits to be agreed to still shows', () => {
  assert.equal(hasUpdate({ managed: managed('a', { latest: '2.0.0' }) }), true)
  assert.equal(hasUpdate({ managed: managed('a', { latest: '2.0.0', pinned: true }) }), false)
  assert.equal(hasUpdate({ managed: managed('a', { pinned: true, pending: { version: '2.0.0', asks: [], new: [] } }) }), true)
  assert.equal(hasUpdate({}), false)
})

test('the list is searched by every word, and narrowed by what is installed, category and store', () => {
  const all = items([here('b')], { modules: [offer('a', 'one', { summary: 'Reads old maps', categories: ['maps'] }), offer('b', 'two')], installed: [managed('b')], stores: [store('one'), store('two')] })
  const ids = (f) => matching(all, { ...NO_FILTER, ...f }).map((i) => i.id)
  assert.deepEqual(ids({}), ['a', 'b'])
  assert.deepEqual(ids({ find: 'MAPS old' }), ['a'])
  assert.deepEqual(ids({ find: 'maps new' }), [])
  assert.deepEqual(ids({ shown: 'installed' }), ['b'])
  assert.deepEqual(ids({ shown: 'new' }), ['a'])
  assert.deepEqual(ids({ category: 'tools' }), ['b'])
  assert.deepEqual(ids({ store: 'one' }), ['a'])
  assert.deepEqual(categoriesOf(all), ['maps', 'tools'])
})

test('each risk is accepted once', () => {
  assert.deepEqual(risks([{ risk: 'key', detail: 'a' }, { risk: 'older', detail: 'b' }, { risk: 'key', detail: 'c' }]), ['key', 'older'])
})

test('notes lose the marks of Markdown and keep their shape', () => {
  assert.deepEqual(notes("## What's new\n\n- **Faster** lists\n  on old computers\n- See [the guide](https://example.test)\n\nThank you.\nAll of you."), [
    { kind: 'head', text: "What's new" }, { kind: 'item', text: 'Faster lists on old computers' }, { kind: 'item', text: 'See the guide' }, { kind: 'text', text: 'Thank you. All of you.' }])
  assert.deepEqual(notes(undefined), [])
})
