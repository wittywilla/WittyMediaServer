// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { connect } from '../api/http.ts'
import { SduiError } from '../../sdui/errors.ts'
import { appWire, screenRequest } from './wire.ts'

const doc = { version: 9, page: { id: 'home', title: 'Home' }, root: { type: 'Page', id: 'p', children: [] } }
const device = { platform: 'web', formFactor: 'desktop', locale: 'en-GB', capabilities: ['touch'], views: ['player'] }
const size = { width: 1280.4, height: 720, scale: 1.25 }

// A server that answers as renderScreen does: the page with its ETag, or 304 to that ETag.
const server = () => {
  const asked = []
  const fetch = async (address, request) => {
    asked.push({ address, ...request })
    if (address.endsWith('/screens/gone')) return new Response(JSON.stringify({ title: 'No such page', status: 404 }), { status: 404 })
    if (request.headers['If-None-Match'] === '"v1"') return new Response(null, { status: 304, headers: { ETag: '"v1"' } })
    return new Response(JSON.stringify(doc), { status: 200, headers: { ETag: '"v1"', 'Content-Type': 'application/json' } })
  }
  return { asked, wire: appWire(connect({ fetch }), () => 'u1', () => size) }
}

test('the rest of a page’s address goes as query, whatever a page reads from it', () => {
  assert.deepEqual(screenRequest(device, { library: '3', sort: 'released', desc: '0', search: 'or', at: '1794425400', channel: '7', genre: '' }, size).params, { library: '3', query: { sort: 'released', desc: '0', search: 'or', at: '1794425400', channel: '7' } })
})

test('a page is asked for with renderScreen and what this window is', () => {
  const { wire } = server()
  const call = wire.page('movie', device, { item: 'a b', other: 'x' }, '')
  assert.equal(call.method, 'POST')
  assert.equal(call.path, '/screens/movie')
  assert.equal(call.body.width, 1280)
  assert.deepEqual(screenRequest(device, { item: 'a b', other: 'x' }, size), {
    platform: 'web', formFactor: 'desktop', width: 1280, height: 720, scalePercent: 125, locale: 'en-GB',
    capabilities: ['touch'], nativeViews: ['player'], params: { item: 'a b', query: { other: 'x' } },
  })
  assert.equal('params' in screenRequest(device, {}, size), false)
  assert.equal(wire.menu(device, '').path, '/menu')
  assert.equal(wire.diff, null)
  assert.deepEqual(wire.items(device), { platform: 'web', formFactor: 'desktop', width: '1280', height: '720', scalePercent: '125', locale: 'en-GB' }, 'only what getSectionItems takes')
  assert.deepEqual(wire.personalBody({ hidden: ['a'] }), { personal: { hidden: ['a'] } })
})

test('the page comes with its ETag, and asking with it again answers 304', async () => {
  const { asked, wire } = server()
  const first = await wire.ask('POST', '/screens/home', { body: {} })
  assert.deepEqual([first.status, first.etag, first.data], [200, '"v1"', doc])
  assert.equal(asked[0].address, '/api/v2/screens/home')
  const again = await wire.ask('POST', '/api/v2/screens/home', { body: {}, headers: { 'If-None-Match': '"v1"' } })
  assert.deepEqual([again.status, again.data], [304, null])
  assert.equal(asked[1].address, '/api/v2/screens/home', 'an address the server wrote is not given the base twice')
})

test('a problem is an SduiError that keeps its status', async () => {
  const { wire } = server()
  await assert.rejects(wire.ask('POST', '/screens/gone', { body: {} }), (e) => e instanceof SduiError && e.status === 404)
})
