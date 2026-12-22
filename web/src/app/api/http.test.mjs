// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { connect, Failed, noteRefusal, onFault, onHeld } from './http.ts'

const answering = (status, body, headers) => {
  const asked = []
  const fetch = async (address, request) => { asked.push({ address, ...request }); return new Response(body === undefined ? null : JSON.stringify(body), { status, headers }) }
  return { asked, fetch }
}

test('a call goes to the API, with its body as JSON and no token', async () => {
  const { asked, fetch } = answering(200, { ok: 1 })
  assert.deepEqual(await connect({ fetch }).json('POST', '/sessions', { name: 'a' }), { ok: 1 })
  assert.equal(asked[0].address, '/api/v2/sessions')
  assert.equal(asked[0].body, '{"name":"a"}')
  assert.equal(asked[0].headers['Content-Type'], 'application/json')
  assert.equal('Authorization' in asked[0].headers, false)
})

test('a problem is an error that keeps what the server said', async () => {
  const { fetch } = answering(429, { title: 'Too many tries', status: 429, code: 'too_many_tries', detail: 'Wait a minute.', field: '/password' }, { 'Retry-After': '60' })
  await assert.rejects(connect({ fetch }).none('POST', '/sessions', {}), (e) => {
    assert.ok(e instanceof Failed)
    assert.deepEqual([e.code, e.status, e.message, e.field, e.wait], ['too_many_tries', 429, 'Wait a minute.', '/password', 60])
    return true
  })
})

test('being signed out is told, and only that', async () => {
  let told = 0
  const signedOut = () => { told++ }
  await assert.rejects(connect({ signedOut, ...answering(403, { code: 'forbidden', title: 'No', status: 403 }) }).none('GET', '/me'))
  assert.equal(told, 0)
  await assert.rejects(connect({ signedOut, ...answering(401, { code: 'signed_out', title: 'No', status: 401 }) }).none('GET', '/me'))
  assert.equal(told, 1)
})

test('an unreachable server and an answer that is no JSON are errors too', async () => {
  const fetch = async () => { throw new TypeError('failed') }
  await assert.rejects(connect({ fetch }).none('GET', '/me'), (e) => e.code === 'unreachable' && e.status === 0)
  await assert.rejects(connect({ fetch: async () => new Response('<p>', { status: 502 }) }).none('GET', '/me'), (e) => e.code === 'unknown' && e.status === 502)
})

test('a call can add headers, and 304 is an answer, not a failure', async () => {
  const { asked, fetch } = answering(304)
  const r = await connect({ fetch }).raw('POST', '/screens/home', {}, { headers: { 'If-None-Match': '"a1"' } })
  assert.equal(r.status, 304)
  assert.equal(asked[0].headers['If-None-Match'], '"a1"')
  assert.equal(asked[0].headers.Accept, 'application/json')
})

test('a file is sent as it is, with its own type', async () => {
  const { asked, fetch } = answering(200, {})
  const file = new Uint8Array([1, 2, 3])
  await connect({ fetch }).upload('POST', '/themes', file, 'application/zip')
  assert.equal(asked[0].body, file)
  assert.equal(asked[0].headers['Content-Type'], 'application/zip')
})

test('being held for two-step sign-in is told once, and the call is never made again', async () => {
  const told = []
  onHeld((held) => told.push(held))
  for (const [code, held] of [['two_factor_setup', 'setup'], ['two_factor_away', 'away']]) {
    const { asked, fetch } = answering(403, { code, title: 'No', status: 403 })
    await assert.rejects(connect({ fetch, confirm: async () => true }).none('GET', '/items'), (e) => e.code === code)
    assert.equal(asked.length, 1)
    assert.equal(told.at(-1), held)
  }
  await assert.rejects(connect(answering(403, { code: 'forbidden', title: 'No', status: 403 })).none('GET', '/items'))
  noteRefusal(401, 'two_factor_setup')
  assert.equal(told.length, 2)
  onHeld(undefined)
})

test('a server fault is told with its request id, and tries and waits are kept', async () => {
  const faults = []
  onFault((f) => faults.push(f.request))
  await assert.rejects(connect(answering(500, { code: 'internal', title: 'No', status: 500 }, { 'X-Request-Id': 'abc' })).none('GET', '/items'))
  await assert.rejects(connect(answering(500, undefined)).none('POST', '/logs/client', {}))
  assert.deepEqual(faults, ['abc'])
  onFault(undefined)
  await assert.rejects(connect(answering(403, { code: 'pairing_pin', title: 'No', status: 403, triesLeft: 2 })).none('POST', '/x', {}), (e) => e.triesLeft === 2)
})

// Refuses the first `refusals` calls for want of a confirmation, then answers.
const refusing = (refusals) => {
  const sent = []
  const fetch = async (_address, request) => {
    sent.push(request.body)
    const refused = sent.length <= refusals
    return new Response(JSON.stringify(refused ? { code: 'confirm_needed', title: 'No', status: 403 } : { ok: 1 }), { status: refused ? 403 : 200 })
  }
  return { sent, fetch }
}
const confirm = async () => true

test('after a confirmation the same body is sent again', async () => {
  const { sent, fetch } = refusing(1)
  await connect({ fetch, confirm }).json('PUT', '/x', { a: 1 })
  assert.deepEqual(sent, ['{"a":1}', '{"a":1}'])
})

test('with renew, the new body is what is sent after a confirmation', async () => {
  const { sent, fetch } = refusing(1)
  await connect({ fetch, confirm }).json('PUT', '/x', { a: 1 }, { renew: async () => ({ a: 2 }) })
  assert.deepEqual(sent, ['{"a":1}', '{"a":2}'])
})

test('when renew rejects, nothing more is sent and the call fails with that', async () => {
  const { sent, fetch } = refusing(1)
  const more = new Error('more')
  await assert.rejects(connect({ fetch, confirm }).json('PUT', '/x', { a: 1 }, { renew: async () => { throw more } }), (e) => e === more)
  assert.equal(sent.length, 1)
})

test('renew is not called on a cancelled confirmation, or when nothing is refused', async () => {
  let renewed = 0
  const renew = async () => { renewed++ }
  await assert.rejects(connect({ ...refusing(1), confirm: async () => false }).json('PUT', '/x', {}, { renew }))
  await connect({ ...refusing(0), confirm }).json('PUT', '/x', {}, { renew })
  assert.equal(renewed, 0)
})

test('a call refused twice asks only once', async () => {
  let asked = 0
  const { sent, fetch } = refusing(9)
  const counting = async () => { asked++; return true }
  await assert.rejects(connect({ fetch, confirm: counting }).json('PUT', '/x', {}, { renew: async () => ({}) }), (e) => e.code === 'confirm_needed')
  assert.deepEqual([asked, sent.length], [1, 2])
})
