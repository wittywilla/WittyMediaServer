// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'

test('frame: the page\'s colours become the theme\'s #rrggbbaa', async () => {
  const { toHex } = await import('./inputs.ts')
  assert.equal(toHex('rgb(23, 26, 33)'), '#171a21ff')
  assert.equal(toHex('rgba(232, 234, 240, 0.1)'), '#e8eaf01a')
  assert.equal(toHex('rgb(99 52 255 / 50%)'), '#6334ff80')
  assert.equal(toHex('color(srgb 1 0 0.5 / 0.5)'), '#ff008080')
  assert.equal(toHex('red'), null)
})

test('frame: the current entry is the one the address is in, the longest route winning', async () => {
  const { currentEntry } = await import('./inputs.ts')
  const menu = { version: 9, formFactor: 'web', overflow: 'more', items: [
    { id: 'home', label: 'Home', icon: '', kind: '', route: '/', placement: '' },
    { id: 'lib-1', label: 'Films', icon: '', kind: '', route: '/library/1', placement: '' },
    { id: 'settings', label: 'Settings', icon: '', kind: '', route: '/settings', placement: '' },
  ] }
  assert.equal(currentEntry(menu, '/'), 'home')
  assert.equal(currentEntry(menu, '/library/1'), 'lib-1')
  assert.equal(currentEntry(menu, '/library/12'), '')
  assert.equal(currentEntry(menu, '/settings/users'), 'settings')
  assert.equal(currentEntry(null, '/'), '')
})

test('frame: the device groups the menu and chooses its overflow', async () => {
  const { arrangedMenu } = await import('./inputs.ts')
  const menu = { version: 9, formFactor: 'web', overflow: 'more', items: [
    { id: 'home', label: 'Home', icon: '', kind: '', route: '/', placement: '' },
    { id: 'lib-1', label: 'Films', icon: '', kind: '', route: '/library/1', placement: '' },
  ] }
  const groupOf = (id) => (id === 'lib-1' ? 'Watch' : '')
  assert.deepEqual(arrangedMenu(menu, {}, groupOf, (g) => g), menu)
  const grouped = arrangedMenu(menu, { grouped: true, overflow: 'scroll' }, groupOf, (g) => 'G:' + g)
  assert.equal(grouped.overflow, 'scroll')
  assert.equal(grouped.items[0].group, undefined)
  assert.equal(grouped.items[1].group, 'G:Watch')
})
