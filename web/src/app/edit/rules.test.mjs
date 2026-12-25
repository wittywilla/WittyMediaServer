// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { clock, mayDeleteCollection, mayMakeCollection, mayManage, maySave, mayShare, secondsOf, titleEdit, isHomeVideo } from './rules.ts'

const who = (role) => ({ role })
const limits = (sharing) => ({ features: { sharing } })

test('only an administrator manages titles; anyone unknown does not', () => {
  assert.equal(mayManage(who('admin')), true)
  for (const me of [who('adult'), who('kids'), who('guest'), who('later'), null, undefined]) assert.equal(mayManage(me), false)
})

test('a share link needs an adult, links on and a profile that may share', () => {
  assert.equal(mayShare(who('adult'), true, limits(true)), true)
  assert.equal(mayShare(who('adult'), false, limits(true)), false)
  assert.equal(mayShare(who('adult'), undefined, limits(true)), false)
  assert.equal(mayShare(who('adult'), true, limits(false)), false)
  assert.equal(mayShare(who('admin'), true, null), false)
  assert.equal(mayShare(who('kids'), true, limits(true)), false)
  assert.equal(mayShare(who('guest'), true, limits(true)), false)
})

test('saving and collections: a guest nothing, a child makes and deletes none', () => {
  assert.equal(maySave(who('kids')), true)
  assert.equal(maySave(who('guest')), false)
  assert.equal(mayMakeCollection(who('kids')), false)
  assert.equal(mayDeleteCollection(who('adult'), { mine: true }), true)
  assert.equal(mayDeleteCollection(who('adult'), { mine: false }), false)
  assert.equal(mayDeleteCollection(who('admin'), { mine: false }), true)
  assert.equal(mayDeleteCollection(who('kids'), { mine: true }), false)
  assert.equal(mayDeleteCollection(who('admin'), { mine: true, system: 'watchlater' }), false)
})

test('times as typed', () => {
  assert.equal(secondsOf('1:05'), 65)
  assert.equal(secondsOf(''), null)
  assert.ok(Number.isNaN(secondsOf('1:75')))
  assert.ok(Number.isNaN(secondsOf('soon')))
  assert.equal(clock(3725), '1:02:05')
})

test('only what changed is saved, with the locks set by hand', () => {
  const fields = [{ name: 'title', value: 'A', locked: false }, { name: 'year', value: '2000', locked: true }]
  assert.deepEqual(titleEdit(fields, { title: 'B', year: '2000' }, { year: false }), { fields: [{ name: 'title', value: 'B' }], unlock: ['year'] })
})

test('a home video is told by its library', () => {
  assert.equal(isHomeVideo('videos'), true)
  assert.equal(isHomeVideo('photos'), true)
  for (const k of ['movies', 'shows', 'anime', 'discs', undefined]) assert.equal(isHomeVideo(k), false)
})
