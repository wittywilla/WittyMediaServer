// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { isGuideAddress, moduleAddress } from './addressLookup.ts'

const list = {
  modules: [{
    id: 'sample',
    routes: [
      { pattern: '/sample/{item}', page: 'sample-one', params: { item: '{item}' } },
      { pattern: '/sample/new', page: 'sample-new', params: {} },
      { pattern: '/sample/{item}/log/{name}', page: 'sample-log', params: { item: '{item}', name: '{name}', find: '?find', of: 'all' } },
      { pattern: '//elsewhere', page: 'sample-bad', params: {} },
    ],
  }],
}

test('a declared address is its page, with what the path and query give it', () => {
  assert.deepEqual(moduleAddress(list, '/sample/a%20b', ''), { page: 'sample-one', params: { item: 'a b' } })
  assert.deepEqual(moduleAddress(list, '/sample/3/log/x', '?find=y'), { page: 'sample-log', params: { item: '3', name: 'x', find: 'y', of: 'all' } })
})

test('a fixed part wins over a variable one', () => {
  assert.equal(moduleAddress(list, '/sample/new', '').page, 'sample-new')
})

test('an address nothing declares is nobody’s', () => {
  for (const path of ['/sample', '/sample/1/log', '/other/1', '//elsewhere']) assert.equal(moduleAddress(list, path, ''), null)
  assert.equal(moduleAddress({ modules: [] }, '/sample/1', ''), null)
})

test('the guide’s own names', () => {
  assert.equal(isGuideAddress('/tv/guide'), true)
  assert.equal(isGuideAddress('/tv/recordings/'), true)
  assert.equal(isGuideAddress('/tv/sets'), false)
})
