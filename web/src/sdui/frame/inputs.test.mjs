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

test('frame: an entry that opens an address opens only web addresses, with no way back to the app', async () => {
  const { act, hrefFor } = await import('./act.ts')
  const done = []
  const d = { go: (to) => done.push(['go', to]), back: () => done.push(['back']), open: (url) => done.push(['open', url]) }
  act({ type: 'navigate', to: '/library/1' }, d)
  act({ type: 'external', url: 'https://example.org/help' }, d)
  act({ type: 'external', url: 'javascript:alert(1)' }, d)
  act({ type: 'external', url: 'search-ms:query=x' }, d)
  act(null, d)
  assert.deepEqual(done, [['go', '/library/1'], ['open', 'https://example.org/help']])
  assert.equal(hrefFor({ type: 'navigate', to: '/settings' }), '/settings')
  assert.equal(hrefFor({ type: 'external', url: 'https://example.org/' }), undefined)
  assert.equal(hrefFor(null), undefined)
})

test('frame: the current entry follows the address, and what was opened by hand closes', async () => {
  const { followAddress } = await import('./act.ts')
  const menu = { version: 9, formFactor: 'web', overflow: 'more', items: [
    { id: 'home', label: 'Home', icon: '', kind: '', route: '/', placement: '' },
    { id: 'lib-1', label: 'Films', icon: '', kind: '', route: '/library/1', placement: '' },
  ] }
  const s = { current: 'home', route: '/', open: false, drawer: null, more: true, group: 'Watch', clock: '10:00', scrolled: false }
  const next = followAddress(s, menu, '/library/1/item/4', '?tab=cast')
  assert.equal(next.current, 'lib-1')
  assert.equal(next.route, '/library/1/item/4?tab=cast')
  assert.equal(next.more, false)
  assert.equal(next.group, '')
  assert.equal(next.clock, '10:00')
  assert.equal(followAddress(next, menu, '/library/1/item/4', '?tab=cast'), next, 'the same address keeps the same state')
})

test('frame: the clock changes at the start of each minute', async () => {
  const { untilNextMinute } = await import('./act.ts')
  assert.equal(untilNextMinute(new Date(2026, 0, 1, 10, 0, 59, 990)), 30)
  assert.equal(untilNextMinute(new Date(2026, 0, 1, 10, 0, 0, 0)), 60020)
})

test('frame: a frame that fails to load says so, and loads again when asked', async () => {
  const { makeLoader } = await import('./load.ts')
  let tries = 0
  const l = makeLoader(async () => { tries++; if (tries === 1) throw new Error('offline'); return 'pkg' })
  await assert.rejects(l.load(), /offline/)
  assert.match(String(l.failed()), /offline/)
  assert.equal(await l.again(), 'pkg')
  assert.equal(l.failed(), null)
  assert.equal(await l.load(), 'pkg')
  assert.equal(tries, 2, 'loaded once it worked')
})

test('frame: the corner is the view\'s, and closing it from the frame stops the view', async () => {
  const { cornerClosed, cornerState } = await import('./corner.ts')
  const stop = () => {}
  assert.deepEqual(cornerState({ label: 'Live TV', to: '/tv/watch/7', stop }), { label: 'Live TV', to: '/tv/watch/7' })
  assert.equal(cornerState(null), null)
  const on = { corner: { label: 'Live TV', to: '/tv/watch/7' } }
  assert.equal(cornerClosed(on, { corner: null }, null), true, 'Close: cleared with no action')
  assert.equal(cornerClosed(on, { corner: null }, { type: 'navigate', to: '/tv/watch/7' }), false, 'Expand opens its page instead')
  assert.equal(cornerClosed(on, on, null), false)
  assert.equal(cornerClosed({ corner: null }, { corner: null }, null), false)
})
