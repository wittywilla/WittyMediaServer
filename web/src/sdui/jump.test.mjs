// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { applyItems, itemsAt, jumpedOf, prependItems } from './model.ts'

const card = (id) => ({ type: 'Card', id })
const grid = { type: 'Grid', id: 'g', props: { more: { url: '/i?cursor=30&library=1' } }, children: [card('a'), card('b')] }

test('a letter is asked in place of the cursor', () => {
  assert.equal(itemsAt('/i?cursor=30&library=1', { startsAt: 'm' }), '/i?library=1&startsAt=m')
})

test('a grid jumped into says where it begins, and earlier titles go in front', () => {
  const at = applyItems(grid, { version: 1, section: 'g', replace: true, cursor: 90, items: [card('m'), card('n')], next: '/i?cursor=92' }, '/i?startsAt=m')
  assert.deepEqual(jumpedOf(at), { at: 90, step: 2, url: '/i?startsAt=m' })
  const earlier = prependItems(at, { version: 1, section: 'g', items: [card('k'), card('l'), card('m')] }, 88)
  assert.deepEqual(earlier.children.map((c) => c.id), ['k', 'l', 'm', 'n'])
  assert.equal(jumpedOf(earlier).at, 88)
  assert.equal(jumpedOf(prependItems(at, { version: 1, section: 'g', items: [] }, 0)), undefined)
})
