// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { BridgeError } from './bridge.ts'
import { finishDialog, giveResult, onDialogs, OPENER, openDialogs, openView, openViewDialog } from './open.ts'

test('a dialog view is listed while open, and its close settles the promise with the result', async () => {
  let heard = 0
  const stop = onDialogs(() => { heard++ })
  const before = openDialogs()
  const result = openViewDialog('files', 'pick', { library: '3' })
  const open = openDialogs()
  assert.notEqual(open, before, 'a new list, so React draws it again')
  assert.equal(open.length, before.length + 1)
  const d = open[open.length - 1]
  assert.deepEqual({ module: d.module, view: d.view, params: d.params }, { module: 'files', view: 'pick', params: { library: '3' } })
  finishDialog(d.id, { folders: ['/media'] })
  assert.deepEqual(await result, { folders: ['/media'] })
  assert.equal(openDialogs().length, before.length)
  finishDialog(d.id, 'again')
  assert.equal(heard, 2, 'opened and closed, and closing twice is nothing')
  stop()
})

test('a dialog closed without choosing gives undefined, and the last opened is on top', async () => {
  const first = openViewDialog('m', 'a')
  const second = openViewDialog('m', 'b')
  const [a, b] = openDialogs().slice(-2)
  assert.equal(b.view, 'b')
  finishDialog(b.id)
  finishDialog(a.id)
  assert.equal(await second, undefined)
  assert.equal(await first, undefined)
})

test('what opens a dialog is at most 16 KB', async () => {
  await assert.rejects(openViewDialog('m', 'a', { x: 'a'.repeat(16 * 1024) }), BridgeError)
})

test('a page view’s opener hears its result once', async () => {
  let went = null
  const result = openView((to, options) => { went = { to, options } }, 'm', 'pick', { a: 1 })
  assert.equal(went.to, '/views/m/pick?params=' + encodeURIComponent('{"a":1}'))
  const id = went.options.state[OPENER]
  giveResult(id, 'chosen')
  giveResult(id, 'again')
  assert.equal(await result, 'chosen')
  giveResult(42, 'not an id')
})
