// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import {
  answer, badResult, buildHello, BridgeError, CODES, createBridge, failure, fillRoute, findOperation, isBinaryType, pagePath,
  paramsFromSearch, parseMessage, playTarget, route, themeFrom, TOKEN_KEYS, viewPath, wholeAddress,
  CONTROL_KEYS, controlOfKey, isPlayerView, HANDED_KEYS, isBackKeyName, SKIP_SECONDS, imagesOf,
  readerOf, readerParams, readerInfo, readerTarget, sizeFromRange, moduleStreamPath,
} from './bridge.ts'

// Handlers that write down what they were asked, and answer what a server would.
function fakes(over = {}) {
  const asked = []
  const note = (name) => (...args) => { asked.push([name, ...args]) }
  const kept = new Map([['seen', 3]])
  const h = {
    hello: () => ({ hello: true }),
    theme: () => ({ mode: 'dark' }),
    call: async (p) => { asked.push(['call', p]); return p.operation === 'bytes' ? new ArrayBuffer(4) : { ok: true } },
    socket: async (p) => { asked.push(['socket', p]); return { url: 'ws://h/s' } },
    media: async (p) => { asked.push(['media', p]); return { url: 'http://h/m' } },
    image: async (p) => { asked.push(['image', p]); return { url: 'http://h/i' } },
    navigate: note('navigate'), play: note('play'), notify: note('notify'), resize: note('resize'), close: note('close'), key: note('key'), controls: note('controls'),
    save: async (p) => { asked.push(['save', p.name]); return { saved: true } },
    storageGet: async (k) => kept.get(k),
    storageSet: async (k, v) => { kept.set(k, v) },
    storageRemove: async (k) => { kept.delete(k) },
    storageKeys: async () => [...kept.keys()],
    settingsGet: async () => ({ a: 1 }),
    settingsSave: async (v) => ({ a: 1, ...v }),
    ...over,
  }
  return { h, asked, kept }
}
const req = (method, params, id = 1) => ({ jsonrpc: '2.0', id, method, ...(params !== undefined && { params }) })
const codeOf = async (method, params, h = fakes().h) => {
  const out = await answer(req(method, params), h)
  return out.message.error?.data?.code ?? 'ok'
}

test('a message is sorted, and a broken envelope is dropped', () => {
  assert.equal(parseMessage(null), null)
  assert.equal(parseMessage({ jsonrpc: '1.0', id: 1, method: 'hello' }), null)
  assert.equal(parseMessage({ jsonrpc: '2.0', method: 'hello' }), null, 'no id')
  assert.equal(parseMessage({ jsonrpc: '2.0', id: 0, method: 'hello' }), null, 'ids start at 1')
  assert.equal(parseMessage({ jsonrpc: '2.0', id: 1.5, method: 'hello' }), null)
  assert.equal(parseMessage({ jsonrpc: '2.0', id: 1, method: 'hello', params: [] }), null, 'params is an object')
  assert.equal(parseMessage({ jsonrpc: '2.0', id: 1, method: 'hello', extra: 1 }), null)
  assert.deepEqual(parseMessage(req('hello')), { kind: 'request', request: req('hello') })
  assert.deepEqual(parseMessage({ jsonrpc: '2.0', id: 4, result: true }), { kind: 'answer', id: 4, result: true })
})

test('params that do not fit the schema are refused with WM3002, and nothing is called', async () => {
  const { h, asked } = fakes()
  const misfits = [
    ['call', undefined], ['call', { operation: '1bad' }], ['call', { operation: 'ok', path: { id: 1.5 } }], ['call', { operation: 'ok', extra: 1 }],
    ['call', { operation: 'ok', query: { a: {} } }],
    ['navigate', { view: 'a', page: 'b' }], ['navigate', {}], ['navigate', { view: 'bad name' }], ['navigate', { page: '' }],
    ['navigate', { view: 'a', params: { x: {} } }],
    ['play', { item: '1', stream: 'https://x' }], ['play', { stream: 'ftp://x' }], ['play', { item: '1', at: -1 }],
    ['cast', { item: '1', view: 'v' }],
    ['notify', { text: 'x'.repeat(201) }], ['notify', { text: 'x', tone: 'loud' }],
    ['resize', { height: 20001 }], ['resize', { height: 1.5 }],
    ['image', { item: '1', kind: 'huge' }], ['image', { item: '1', width: 4097 }], ['image', { item: '' }],
    ['pickImage', { kind: 'poster' }],
    ['socket', { operation: 'x' }], ['media', {}], ['media', { stream: '' }], ['media', { stream: 5 }], ['media', { stream: '/x', operationId: 'clip' }], ['socket', { stream: '/x' }],
    ['storage.get', { key: '' }], ['storage.get', { key: 'k'.repeat(129) }], ['storage.remove', { key: '..' }], ['storage.set', { key: 'a' }],
    ['settings.save', { values: [] }], ['settings.get', { a: 1 }], ['hello', { a: 1 }],
    ['save', { name: 'a/b', type: 'text/plain', data: 'x' }], ['save', { name: '..', type: 'text/plain', data: 'x' }],
    ['save', { name: 'a', type: 'Text/Plain', data: 'x' }], ['save', { name: 'a', type: 'text/plain', data: 5 }],
    ['save', { name: 'x'.repeat(121), type: 'text/plain', data: 'x' }],
  ]
  for (const [method, params] of misfits) assert.equal(await codeOf(method, params, h), CODES.misfit, `${method} ${JSON.stringify(params)}`)
  assert.deepEqual(asked, [])
})

test('the SDK limits are held to before the server is asked', async () => {
  const { h, asked } = fakes()
  assert.equal(await codeOf('navigate', { view: 'v', params: { x: 'a'.repeat(4096) } }, h), CODES.misfit, 'navigate params over 4 KB')
  assert.equal(await codeOf('navigate', { view: 'v', params: { x: 'a'.repeat(4000) } }, h), 'ok')
  assert.equal(await codeOf('storage.set', { key: 'k', value: 'a'.repeat(65536) }, h), CODES.misfit, 'a value over 64 KB')
  assert.equal(await codeOf('storage.set', { key: 'k'.repeat(128), value: 'small' }, h), 'ok', 'a key of 128 characters')
  assert.equal(await codeOf('close', { result: 'a'.repeat(65536) }, h), CODES.misfit, 'a result over 64 KB')
  assert.equal(await codeOf('settings.save', { values: { a: 'a'.repeat(65536) } }, h), CODES.misfit)
  const big = await answer(req('save', { name: 'big.bin', type: 'application/octet-stream', data: new ArrayBuffer(64 * 1024 * 1024 + 1) }), h)
  assert.equal(big.message.error.data.code, CODES.tooBig)
  assert.equal(big.message.error.data.status, 413)
  assert.equal(await codeOf('save', { name: 'report.csv', type: 'text/csv; charset=utf-8', data: 'a,b' }, h), 'ok')
  assert.equal(await codeOf('save', { name: 'pic.png', type: 'image/png', data: new Blob(['x']) }, h), 'ok')
  assert.deepEqual(asked.map((a) => a[0]), ['navigate', 'save', 'save'], 'only what fitted reached a handler')
})

test('what opened a view is at most 16 KB', () => {
  assert.deepEqual(paramsFromSearch('?item=12'), { item: '12' })
  assert.deepEqual(paramsFromSearch(new URL('http://x' + viewPath('play', 'game', { item: '7', n: 2, on: true })).search), { item: '7', n: 2, on: true })
  assert.deepEqual(paramsFromSearch(''), {})
  assert.throws(() => paramsFromSearch('?params=' + encodeURIComponent(JSON.stringify({ x: 'a'.repeat(16 * 1024) }))), (e) => e instanceof BridgeError && e.problem.code === CODES.misfit)
  assert.throws(() => paramsFromSearch('?params=%5B1%5D'), BridgeError, 'an array is not params')
  assert.throws(() => paramsFromSearch('?params=nope'), BridgeError)
})

test('each method goes to its handler, with the result in the bridge shape', async () => {
  const { h, asked } = fakes()
  const result = async (method, params) => (await answer(req(method, params), h)).message.result
  assert.deepEqual(await result('hello'), { hello: true })
  assert.deepEqual(await result('call', { operation: 'list', query: { a: 1 } }), { ok: true })
  assert.deepEqual(await result('socket', { operationId: 'live', path: { id: 4 } }), { url: 'ws://h/s' })
  assert.deepEqual(await result('media', { operationId: 'clip' }), { url: 'http://h/m' })
  assert.deepEqual(await result('image', { item: '9', kind: 'motion' }), { url: 'http://h/i' })
  assert.deepEqual(await result('navigate', { page: 'detail', params: { item: '3' } }), {})
  assert.deepEqual(await result('play', { item: '5' }), {})
  assert.deepEqual(await result('cast', {}), { cancelled: true })
  assert.equal(await result('pickImage', { kind: 'logo' }), null)
  assert.deepEqual(await result('notify', { text: 'Saved', tone: 'success' }), {})
  assert.deepEqual(await result('resize', { height: 300 }), {})
  assert.deepEqual(await result('close', { result: { folders: ['/a'] } }), {})
  assert.deepEqual(await result('save', { name: 'a.txt', type: 'text/plain', data: 'x' }), { saved: true })
  assert.deepEqual(await result('storage.get', { key: 'seen' }), { value: 3 })
  assert.deepEqual(await result('storage.get', { key: 'none' }), {}, 'a key not kept has no value')
  assert.deepEqual(await result('storage.set', { key: 'n', value: null }), {})
  assert.deepEqual(await result('storage.keys'), { keys: ['seen', 'n'] })
  assert.deepEqual(await result('storage.remove', { key: 'n' }), {})
  assert.deepEqual(await result('settings.get'), { values: { a: 1 } })
  assert.deepEqual(await result('settings.save', { values: { b: 2 } }), { values: { a: 1, b: 2 } })
  assert.deepEqual(asked.map((a) => a[0]), ['call', 'socket', 'media', 'image', 'navigate', 'play', 'notify', 'resize', 'close', 'save'])
  assert.deepEqual(asked.find((a) => a[0] === 'play')[1], { item: '5' })
})

test('bytes in an answer are transferred, not copied', async () => {
  const out = await answer(req('call', { operation: 'bytes' }), fakes().h)
  assert.ok(out.message.result instanceof ArrayBuffer)
  assert.deepEqual(out.transfer, [out.message.result])
})

test('reader calls and unknown methods are answered, not left waiting', async () => {
  for (const m of ['reader.info', 'reader.page', 'reader.progress']) assert.equal(await codeOf(m, { n: 1 }), CODES.notReader)
  const unknown = await answer(req('launchRockets'), fakes().h)
  assert.equal(unknown.message.error.code, -32601)
})

test('a failure has the bridge shape, with the problem as data', async () => {
  const thrown = { status: 409, code: 'WM4021', message: 'The view’s storage is full', fix: 'Keep less' }
  const out = await answer(req('storage.set', { key: 'k', value: 1 }, 7), fakes({ storageSet: async () => { throw thrown } }).h)
  assert.deepEqual(out.message, {
    jsonrpc: '2.0', id: 7,
    error: { code: -32000, message: 'The view’s storage is full', data: { status: 409, code: 'WM4021', title: 'The view’s storage is full', fix: 'Keep less' } },
  })
  const plain = failure(2, new Error('boom'))
  assert.equal(plain.error.data.status, 500)
  assert.equal(typeof plain.error.data.title, 'string')
  for (const k of Object.keys(plain)) assert.ok(['jsonrpc', 'id', 'error'].includes(k))
  for (const k of Object.keys(plain.error)) assert.ok(['code', 'message', 'data'].includes(k))
  const bad = failure(3, new BridgeError({ status: 400, code: 'WM3002', title: 'x' }))
  assert.equal(bad.error.data.code, 'WM3002')
})

test('hello has exactly the schema’s fields and tokens', () => {
  const vars = { '--bg': 'rgb(1, 2, 3)', '--bg-2': 'rgb(4, 5, 6)', '--fg': 'rgb(7, 8, 9)', '--radius': '10px', '--font': 'Inter, sans-serif' }
  const theme = themeFrom((v) => vars[v] ?? '', 'light')
  assert.deepEqual(Object.keys(theme.tokens).sort(), [...TOKEN_KEYS].sort())
  assert.deepEqual(Object.keys(theme.tokens).sort(), ['accent', 'border', 'danger', 'field', 'focus', 'font', 'onAccent', 'radius', 'surface', 'surfaceRaised', 'text', 'textMuted'])
  assert.equal(theme.mode, 'light')
  assert.equal(theme.tokens.radius, 10)
  assert.equal(theme.tokens.surface, 'rgb(1, 2, 3)')
  for (const k of TOKEN_KEYS) if (k !== 'radius') assert.ok(typeof theme.tokens[k] === 'string' && theme.tokens[k].length > 0 && theme.tokens[k].length <= 200, k)
  assert.equal(themeFrom(() => 'x'.repeat(65), 'odd').tokens.surface.length <= 64, true, 'too long a colour falls back')
  assert.equal(themeFrom(() => '', 'odd').mode, 'dark')

  const long = `"Source Serif 4", Georgia, ${Array.from({ length: 30 }, (_, i) => `"Another Face ${i}"`).join(', ')}, serif`
  const font = themeFrom((v) => v === '--font' ? long : '', 'light').tokens.font
  assert.ok(font.length <= 200 && font.startsWith('"Source Serif 4", Georgia, ') && font.endsWith(', serif'), 'a long font list keeps its first names and its last')

  const hello = buildHello({
    module: { module: 'wittyplay', api: '7' }, view: 'player', params: { item: '42' },
    person: { id: 'acc_1', name: 'Sam', admin: false }, device: 'tv', platform: 'web', theme, locale: 'nl',
  })
  assert.deepEqual(Object.keys(hello).sort(), ['api', 'can', 'device', 'locale', 'module', 'params', 'person', 'platform', 'theme', 'view'])
  assert.deepEqual(hello.person, { id: 'acc_1', name: 'Sam', admin: false })
  assert.equal(typeof hello.person.id, 'string')
  assert.equal(hello.device, 'tv')
  assert.equal(buildHello({ ...hello, module: { module: 'm', api: '7' }, device: 'headset', params: undefined }).device, 'web')
  assert.deepEqual(buildHello({ ...hello, module: { module: 'm', api: '7' }, params: undefined }).params, {})
  assert.throws(() => buildHello({ ...hello, module: { module: 'm', api: '7' }, params: { x: 'a'.repeat(16 * 1024) } }), BridgeError)
})

test('routes are filled from listViews’ operations', () => {
  const m = { operations: [
    { id: 'room', method: 'GET', path: '/rooms/{id}', bytesBody: false, socket: false },
    { id: 'live', method: 'GET', path: '/rooms/{id}/live', bytesBody: false, socket: true },
    { id: 'put', method: 'PUT', path: '/clips/{id}', bytesBody: true, socket: false },
  ] }
  assert.equal(fillRoute('/rooms/{id}/live', { id: 'a b' }, { since: 'x', n: 2 }), '/rooms/a%20b/live?since=x&n=2')
  assert.throws(() => fillRoute('/rooms/{id}', {}), BridgeError)
  assert.equal(findOperation(m, 'room', 'call').path, '/rooms/{id}')
  assert.throws(() => findOperation(m, 'live', 'call'), BridgeError, 'a socket is not called')
  assert.throws(() => findOperation(m, 'room', 'socket'), BridgeError)
  assert.throws(() => findOperation(m, 'put', 'media'), BridgeError)
  assert.throws(() => findOperation(m, 'nope', 'call'), (e) => e.problem.status === 404)
  assert.equal(wholeAddress('/api/v2/modules/m/rooms/4/live?sig=1', 'https://home.test/views/m/v', true), 'wss://home.test/api/v2/modules/m/rooms/4/live?sig=1')
  assert.equal(wholeAddress('/api/v2/modules/m/clip?sig=1', 'http://home.test/', false), 'http://home.test/api/v2/modules/m/clip?sig=1')
  for (const t of ['image/png', 'audio/ogg; codecs=opus', 'video/mp4', 'application/octet-stream']) assert.ok(isBinaryType(t), t)
  for (const t of ['application/json', 'text/plain', null]) assert.ok(!isBinaryType(t), String(t))
})

test('pages and dialogs: where navigate goes, and what a folders dialog may give', () => {
  const rules = [{ route: '/item/{item}', page: 'detail', params: { item: '{item}' } }, { route: '/games', page: 'games' }]
  assert.equal(pagePath('detail', { item: '3', tab: 'x' }, rules), '/item/3?tab=x')
  assert.equal(pagePath('games', {}, rules), '/games')
  assert.equal(pagePath('mine', { a: 1 }, rules), '/page/mine?a=1')
  assert.equal(badResult('folders', { folders: ['/media/films', 'D:\\Games'] }), null)
  assert.notEqual(badResult('folders', { folders: ['relative'] }), null)
  assert.notEqual(badResult('folders', ['/a']), null)
  assert.equal(badResult(undefined, 'anything'), null)
  assert.equal(badResult('folders', undefined), null, 'closed without choosing')
})

test('a player view claims the kinds it names, the first in the list winning', () => {
  const list = { modules: [
    { module: 'one', views: [{ name: 'play' }], players: [{ view: 'play', mediaKinds: ['game'] }] },
    { module: 'two', views: [{ name: 'p' }], players: [{ view: 'p', mediaKinds: ['game', 'rom'] }] },
    { module: 'ghost', views: [], players: [{ view: 'gone', mediaKinds: ['movie'] }] },
  ] }
  assert.deepEqual(playTarget(list, 'game'), { module: 'one', view: 'play' })
  assert.deepEqual(playTarget(list, 'rom'), { module: 'two', view: 'p' })
  assert.equal(playTarget(list, 'movie'), null, 'a player whose view is missing')
  assert.equal(playTarget(list, undefined), null)
  assert.equal(playTarget(null, 'game'), null)
  assert.deepEqual(playTarget(list, 'video', { module: 'two', moduleKind: 'game' }), { module: 'two', view: 'p' }, 'the item’s own module first')
  assert.deepEqual(playTarget(list, 'video', { moduleKind: 'rom' }), { module: 'two', view: 'p' })
})

test('the bridge answers on the port, and asks back with a second to answer', async () => {
  const posted = []
  const b = createBridge(fakes().h, (out) => posted.push(out), 30)
  await b.receive(req('storage.keys', undefined, 3))
  assert.deepEqual(posted.pop().message, { jsonrpc: '2.0', id: 3, result: { keys: ['seen'] } })
  await b.receive({ nonsense: true })
  assert.equal(posted.length, 0, 'dropped')
  b.tell('visibility', { visible: false })
  assert.deepEqual(posted.pop().message, { jsonrpc: '2.0', method: 'visibility', params: { visible: false } })

  const yes = b.ask('back')
  const asked = posted.pop().message
  assert.equal(asked.method, 'back')
  await b.receive({ jsonrpc: '2.0', id: asked.id, result: true })
  assert.equal(await yes, true)
  assert.equal(await b.ask('back'), false, 'no answer within the time')
  const no = b.ask('back')
  await b.receive({ jsonrpc: '2.0', id: posted.pop().message.id, result: 'yes' })
  assert.equal(await no, false, 'only true counts')
})

test('route refuses before calling', async () => {
  await assert.rejects(route(req('call', { operation: 'x', body: 1, extra: 2 }), fakes().h), BridgeError)
})

test('a player view is asked about the player’s keys, in the shape of controlParams', () => {
  assert.deepEqual(controlOfKey('MediaPlayPause', true), { action: 'pause' })
  assert.deepEqual(controlOfKey('MediaPlayPause', false), { action: 'play' })
  assert.deepEqual(controlOfKey('MediaPlay', true), { action: 'play' })
  assert.deepEqual(controlOfKey('MediaPause', false), { action: 'pause' })
  assert.deepEqual(controlOfKey('MediaStop', true), { action: 'stop' })
  assert.deepEqual(controlOfKey('MediaTrackNext', true), { action: 'next' })
  assert.deepEqual(controlOfKey('MediaTrackPrevious', true), { action: 'previous' })
  for (const k of ['Escape', 'a', 'AudioVolumeUp']) assert.equal(controlOfKey(k, true), null, k)
  // Every action asked fits controlParams: one of its actions, and no value where none is allowed.
  for (const k of Object.keys(CONTROL_KEYS)) {
    const c = controlOfKey(k, true)
    assert.ok(['play', 'pause', 'stop', 'next', 'previous', 'skip'].includes(c.action), k)
    // Only skip carries a value: whole seconds, within a day either way.
    if (c.action === 'skip') assert.ok(Number.isInteger(c.value) && Math.abs(c.value) <= 86400 && c.value !== 0, k)
    else assert.equal('value' in c, false, k)
  }
  controlOfKey('MediaPlay', true).action = 'stop'
  assert.equal(CONTROL_KEYS.MediaPlay.action, 'play', 'what is given is a copy')
})

test('the bridge asks control and hears the view’s answer', async () => {
  const posted = []
  const b = createBridge(fakes().h, (out) => posted.push(out), 30, 40)
  const asked = b.ask('control', controlOfKey('MediaPlayPause', true))
  const m = posted.pop().message
  assert.deepEqual({ method: m.method, params: m.params }, { method: 'control', params: { action: 'pause' } })
  await b.receive({ jsonrpc: '2.0', id: m.id, result: false })
  assert.equal(await asked, false)
  assert.equal(await b.ask('control', { action: 'stop' }), 'silent', 'no answer to stop: the view may be saving')
  posted.length = 0
  const busy = b.ask('control', { action: 'stop' })
  await b.receive({ jsonrpc: '2.0', id: posted.pop().message.id, result: 'refused' })
  assert.equal(await busy, 'refused')
})

test('which views are players', () => {
  const m = { players: [{ view: 'play', mediaKinds: ['game'] }] }
  assert.equal(isPlayerView(m, 'play'), true)
  assert.equal(isPlayerView(m, 'settings'), false)
})

test('play passes at and mini through to the handler', async () => {
  const { h, asked } = fakes()
  await answer(req('play', { item: '5', at: 12.5, mini: true }), h)
  assert.deepEqual(asked.pop(), ['play', { item: '5', at: 12.5, mini: true }])
  assert.equal(await codeOf('play', { item: '5', mini: 'yes' }, h), CODES.misfit)
})

test('a view hands back a key it did not use; only the keys the bridge names', async () => {
  const { h, asked } = fakes()
  assert.deepEqual(await route({ jsonrpc: '2.0', id: 1, method: 'key', params: { key: 'Escape' } }, h), {})
  assert.deepEqual(asked.at(-1), ['key', 'Escape'])
  for (const bad of [undefined, { key: 'a' }, { key: 'Escape', extra: 1 }, { key: 7 }]) {
    await assert.rejects(route({ jsonrpc: '2.0', id: 2, method: 'key', params: bad }, h), BridgeError, JSON.stringify(bad))
  }
  assert.ok(HANDED_KEYS.includes('MediaFastForward'))
  assert.deepEqual(HANDED_KEYS.filter(isBackKeyName), ['Escape', 'GoBack', 'BrowserBack'])
})

test('Rewind and FastForward ask a player view to skip, by as much as the app skips', () => {
  assert.deepEqual(controlOfKey('MediaRewind', true), { action: 'skip', value: -SKIP_SECONDS })
  assert.deepEqual(controlOfKey('MediaFastForward', false), { action: 'skip', value: SKIP_SECONDS })
  assert.ok(SKIP_SECONDS > 0)
  assert.equal(CONTROL_KEYS.MediaFastForward.action, 'skip')
})

test('images signs each item as image does, in order; one failing item fails only itself', async () => {
  const { h, asked } = fakes({ image: async (p) => { asked.push(['image', p]); if (p.item === 'gone') throw new BridgeError({ status: 404, code: 'WM4004', title: 'Not found', detail: 'No such item' }); return { url: `http://h/${p.item}` } } })
  const r = await route({ jsonrpc: '2.0', id: 1, method: 'images', params: { items: ['a', 'gone', 'c'], kind: 'backdrop', width: 300 } }, h)
  assert.deepEqual(r, { images: [{ item: 'a', url: 'http://h/a' }, { item: 'gone', error: { code: 'WM4004', message: 'No such item' } }, { item: 'c', url: 'http://h/c' }] })
  assert.deepEqual(asked.filter((a) => a[0] === 'image')[0], ['image', { item: 'a', kind: 'backdrop', width: 300 }])
  const bad = [undefined, { items: [] }, { items: ['a', 'a'] }, { items: ['a'], kind: 'motion' }, { items: ['a'], extra: 1 },
    { items: Array.from({ length: 201 }, (_, i) => `i${i}`) }, { items: ['a'], width: 0 }, { items: [''] }]
  for (const params of bad) await assert.rejects(route({ jsonrpc: '2.0', id: 2, method: 'images', params }, h), BridgeError, JSON.stringify(params)?.slice(0, 40))
})

test('images signs a few at a time, never more than it is allowed', async () => {
  let now = 0, most = 0
  const h = { image: async (p) => { now++; most = Math.max(most, now); await new Promise((r) => setTimeout(r, 2)); now--; return { url: p.item } } }
  const items = Array.from({ length: 30 }, (_, i) => `i${i}`)
  const out = await imagesOf({ items }, h, 4)
  assert.deepEqual(out.map((x) => x.url), items)
  assert.ok(most <= 4 && most > 1, `at most 4 at once (${most})`)
})

test('a reader view reads its book, and calls that do not fit are refused', async () => {
  const asked = []
  const calls = {
    info: async () => ({ pages: 3 }),
    page: async (n) => { asked.push(['page', n]); return { url: 'http://h/p' } },
    chapter: async (path) => { asked.push(['chapter', path]); return { url: 'http://h/c' } },
    file: async () => ({ url: 'http://h/f', size: 9 }),
    search: async (q) => { asked.push(['search', q]); return { hits: [] } },
    progress: async (position, total) => { asked.push(['progress', position, total]) },
    report: (p) => { asked.push(['report', p.level, p.message]) },
  }
  const { h } = fakes({ reader: () => calls })
  const result = async (m, params) => (await answer(req(m, params), h)).message.result
  assert.deepEqual(await result('reader.info'), { pages: 3 })
  assert.deepEqual(await result('reader.page', { n: 2 }), { url: 'http://h/p' })
  assert.deepEqual(await result('reader.chapter', { path: 'a.html' }), { url: 'http://h/c' })
  assert.deepEqual(await result('reader.file'), { url: 'http://h/f', size: 9 })
  assert.deepEqual(await result('reader.search', { q: 'reef' }), { hits: [] })
  assert.deepEqual(await result('reader.progress', { position: 2.35, total: 9 }), {})
  assert.deepEqual(await result('reader.report', { level: 'warn', message: 'slow' }), {})
  assert.deepEqual(asked, [['page', 2], ['chapter', 'a.html'], ['search', 'reef'], ['progress', 2.35, 9], ['report', 'warn', 'slow']])
  for (const [m, params] of [
    ['reader.page', { n: -1 }], ['reader.page', {}], ['reader.chapter', { path: '' }], ['reader.search', { q: '' }],
    ['reader.progress', { position: 1 }], ['reader.report', { level: 'loud', message: 'x' }], ['reader.info', { n: 1 }],
  ]) assert.equal(await codeOf(m, params, h), CODES.misfit, m)
  for (const m of ['reader.annotations.list', 'reader.settings.get', 'reader.define']) assert.equal(await codeOf(m, {}, h), CODES.misfit, m)
})

test('a view is a reader only for a book its entry lists, and is opened at the saved place', () => {
  const module = { module: 'pages', views: [{ name: 'read' }], readers: [{ view: 'read', formats: ['cbz'] }] }
  assert.deepEqual(readerOf(module, 'read', { item: '7', format: 'cbz' }), { item: '7', format: 'cbz' })
  assert.equal(readerOf(module, 'read', {}), null)
  assert.equal(readerOf(module, 'other', { item: '7', format: 'cbz' }), null)
  assert.throws(() => readerOf(module, 'read', { item: '7', format: 'pdf' }), (e) => e.problem.code === CODES.wrongFormat)
  const list = { modules: [module] }
  assert.deepEqual(readerTarget(list, 'pages', 'cbz'), { module: 'pages', view: 'read' })
  assert.equal(readerTarget(list, 'pages', 'epub'), null)
  assert.equal(readerTarget(list, 'other', 'cbz'), null)
  const reading = { format: 'cbz', title: 'Lantern', module: 'pages', pages: 3 }
  assert.deepEqual(readerParams({ id: '7', year: 2001, progress: { positionMs: 2350 } }, reading), {
    item: '7', format: 'cbz', key: '7', start: 2.35, book: { title: 'Lantern', year: 2001 },
  })
  assert.deepEqual(readerInfo(reading), { pages: 3 })
  assert.equal(sizeFromRange('bytes 0-0/5120'), 5120)
  assert.equal(sizeFromRange(null), null)
})

test('a view says what it takes, with or without an id; unknown words are dropped', async () => {
  const { h, asked } = fakes()
  const posted = []
  const b = createBridge(h, (out) => posted.push(out))
  await b.receive({ jsonrpc: '2.0', method: 'controls', params: { actions: ['play', 'eject', 'stop'] } })
  assert.deepEqual(asked.pop(), ['controls', ['play', 'stop']])
  assert.equal(posted.length, 0)
  await b.receive({ jsonrpc: '2.0', method: 'controls', params: { actions: 'play' } })
  assert.equal(asked.length, 0)
  await b.receive({ jsonrpc: '2.0', id: 4, method: 'controls', params: { actions: [] } })
  assert.deepEqual(asked.pop(), ['controls', []])
  assert.equal(posted.length, 1)
})

test('a stream’s address is this server’s playlist of a module’s stream, and nothing else', () => {
  const base = 'https://home.example/m/sample/live', path = '/api/v2/module-transcodes/s-1_A/index.m3u8'
  assert.equal(moduleStreamPath(path, base), path)
  assert.equal(moduleStreamPath('https://home.example' + path + '?x=1', base), path)
  for (const bad of ['https://other.example' + path, '//other.example' + path, '/api/v2/module-transcodes/a/../../me/index.m3u8', '/api/v2/module-transcodes/a%2Fb/index.m3u8',
    '/api/v2/module-transcodes/a/other.m3u8', '/api/v2/items/1', 'javascript:alert(1)', 'http://[']) assert.throws(() => moduleStreamPath(bad, base), BridgeError, bad)
})

test('a view in a page opens over the window when it plays something or asks for the full screen', async () => {
  const { fillsWindow } = await import('./bridge.ts')
  const m = { players: [{ view: 'player', mediaKinds: ['cd'] }] }
  assert.equal(fillsWindow(m, { name: 'player' }), true)
  assert.equal(fillsWindow(m, { name: 'play', features: ['fullscreen', 'gamepad'] }), true)
  assert.equal(fillsWindow(m, { name: 'map' }), false)
  assert.equal(fillsWindow(m, { name: 'mapping', features: ['gamepad'] }), false)
})
