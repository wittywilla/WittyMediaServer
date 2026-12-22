// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { BridgeError, createBridge, fillRoute, route } from '../views/bridge.ts'
import { confirmed, confirmHeaders, triesAgain } from './confirm.ts'

const needed = (e) => e === 'needed'
const refused = () => 'refused'

test('cancel sends nothing', async () => {
  const sent = []
  await assert.rejects(confirmed('Delete?', async (c) => sent.push(c), async () => null, needed, refused), (e) => e === 'refused')
  assert.deepEqual(sent, [])
})

test('cancel after the server asked sends nothing more, and never a password', async () => {
  const sent = []
  const send = async (c) => { sent.push(c); throw 'needed' }
  await assert.rejects(confirmed(undefined, send, async () => null, needed, refused), (e) => e === 'refused')
  assert.deepEqual(sent, [undefined])
})

test('asked first with words, once; otherwise only when the server says', async () => {
  const sent = []
  const send = async (c) => { sent.push(c); return 'done' }
  const ask = async (_, run) => ({ value: await run({ password: 'p' }) })
  assert.equal(await confirmed('Delete?', send, ask, needed, refused), 'done')
  assert.deepEqual(sent, [{ password: 'p' }])
  sent.length = 0
  assert.equal(await confirmed(undefined, send, async () => assert.fail('not asked'), needed, refused), 'done')
  assert.deepEqual(sent, [undefined])
})

test('the password goes in headers, as its UTF-8 bytes, and never in the address', () => {
  const h = confirmHeaders({ password: 'é€', code: ' 123456 ' })
  assert.equal(Buffer.from(h['x-wms-confirm-password'], 'latin1').toString('utf8'), 'é€')
  assert.equal(h['x-wms-confirm-code'], '123456')
  assert.equal('x-wms-confirm-code' in confirmHeaders({ password: 'p' }), false)
  assert.equal(fillRoute('/cores/{id}', { id: 'a' }, {}), '/cores/a')
})

test('a wrong password or too many tries may be tried again; other refusals are the answer', () => {
  assert.ok(triesAgain(403, 'WM2011'))
  assert.ok(triesAgain(429, 'x'))
  assert.equal(triesAgain(403, 'WM4062'), false)
  assert.equal(triesAgain(500, 'internal'), false)
})

test('a view cannot ask the host for the password', async () => {
  const req = (method, params) => ({ jsonrpc: '2.0', id: 1, method, params })
  for (const m of ['password', 'confirm', 'reauth']) await assert.rejects(route(req(m, {}), {}), BridgeError, m)
  await assert.rejects(route(req('call', { operation: 'x', headers: {} }), {}), BridgeError)
  await assert.rejects(route(req('call', { operation: 'x', confirm: { password: 'p' } }), {}), BridgeError)
  const posted = []
  const b = createBridge({ call: async () => ({ ok: true }) }, (out) => posted.push(out))
  await b.receive(req('call', { operation: 'x', confirm: 'Delete?' }))
  assert.deepEqual(posted[0].message.result, { ok: true })
})
