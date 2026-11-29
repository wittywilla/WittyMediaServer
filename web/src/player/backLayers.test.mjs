// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'
const { backLayers } = await import('./backLayers.ts')
const { openBackEntry } = await import('../ui/backEntry.ts')

// A history that works like a browser's: back() isn't immediate, so it waits until deliver().
function fakeBrowser() {
  const stack = [{ page: 'player' }]
  const heard = new Set()
  const waiting = []
  const pop = () => { stack.pop(); for (const f of [...heard]) f() }
  return {
    stack,
    history: { get state() { return stack[stack.length - 1] }, pushState(s) { stack.push(s) }, back() { waiting.push(pop) } },
    target: { addEventListener(_t, f) { heard.add(f) }, removeEventListener(_t, f) { heard.delete(f) } },
    deliver() { while (waiting.length) waiting.shift()() },
    pressBack: pop,
  }
}
const queue = () => { const q = []; return { later: (f) => q.push(f), run: () => { while (q.length) q.shift()() } } }

test('Back closes what is open, and the player stays', () => {
  const b = fakeBrowser(), q = queue()
  const layers = backLayers((gone) => openBackEntry(b.history, b.target, 'playerOver', gone), q.later)
  let closed = 0
  layers.add(() => closed++)
  assert.equal(b.stack.length, 2)
  b.pressBack()
  assert.equal(closed, 1); assert.equal(b.stack.length, 1); assert.equal(layers.size(), 0)
})

test('closing it another way takes the entry back out, so Back then leaves the player', () => {
  const b = fakeBrowser(), q = queue()
  const layers = backLayers((gone) => openBackEntry(b.history, b.target, 'playerOver', gone), q.later)
  let closed = 0
  const done = layers.add(() => closed++)
  done(); q.run(); b.deliver()
  assert.equal(b.stack.length, 1); assert.equal(closed, 0)
})

test('a sheet handing over to a menu keeps one entry, and the menu stays open', () => {
  const b = fakeBrowser(), q = queue()
  const layers = backLayers((gone) => openBackEntry(b.history, b.target, 'playerOver', gone), q.later)
  let sheet = 0, menu = 0
  const sheetDone = layers.add(() => sheet++)
  // One step: the sheet closes and the menu opens.
  sheetDone()
  layers.add(() => menu++)
  q.run(); b.deliver()
  assert.equal(b.stack.length, 2); assert.equal(sheet, 0); assert.equal(menu, 0); assert.equal(layers.size(), 1)
  b.pressBack()
  assert.equal(menu, 1); assert.equal(b.stack.length, 1)
})

test('two open at once: Back closes the one on top, then the other', () => {
  const b = fakeBrowser(), q = queue()
  const layers = backLayers((gone) => openBackEntry(b.history, b.target, 'playerOver', gone), q.later)
  const closed = []
  layers.add(() => closed.push('panel'))
  layers.add(() => closed.push('menu'))
  b.pressBack()
  assert.deepEqual(closed, ['menu']); assert.equal(b.stack.length, 2)
  b.pressBack()
  assert.deepEqual(closed, ['menu', 'panel']); assert.equal(b.stack.length, 1)
})
