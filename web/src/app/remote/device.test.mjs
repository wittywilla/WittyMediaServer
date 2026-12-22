// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// node --experimental-strip-types --test web/src/app/remote/device.test.mjs
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { Device } from './device.ts'

const words = { nothing: 'nothing', cant: 'cant', end: 'end', start: 'start', late: 'late' }
const until = async (is) => { for (let i = 0; i < 400 && !is(); i++) await new Promise((r) => setTimeout(r, 5)); assert.ok(is(), 'it never happened: ' + is) }

/** A made-up server and page: what was sent to one and done on the other, and a way to send commands. */
function rig(over = {}) {
  const sent = [], opened = [], pressed = []
  let line = null, id = '', n = 0
  const http = {
    json: async (method, path, body) => { sent.push([method, path, body]); return path.endsWith('/devices') ? { deviceId: body.deviceId || 'dev1' } : {} },
    none: async (method, path, body) => { sent.push([method, path, body]) },
    raw: async (method, path, body, o) => {
      const stream = new ReadableStream({ start(c) { line = c; o.signal.addEventListener('abort', () => { try { c.close() } catch { /* closed already */ } }) } })
      return { body: stream }
    },
  }
  const say = (event, data) => line.enqueue(new TextEncoder().encode(`event: ${event}\ndata: ${JSON.stringify(data)}\n\n`))
  const device = new Device({
    http, kind: 'web', words, open: (item, at) => opened.push([item, at]), home: () => opened.push(['home']), press: (k) => pressed.push(k),
    keep: { get: () => id, set: (v) => { id = v } }, hidden: () => false, ...over,
  })
  const answers = () => sent.filter(([, p]) => p.endsWith('/ack')).map(([, , b]) => b)
  return {
    device, sent, opened, pressed, answers,
    kept: () => id,
    states: () => sent.filter(([, p]) => p.endsWith('/state')).map(([, , b]) => b),
    async on() { device.allow(true); await until(() => line); say('hello', {}); await until(() => device.id) },
    say,
    async ask(command) { const cid = 'c' + ++n; say('command', { ...command, id: cid }); await until(() => answers().some((a) => a.id === cid)); return answers().find((a) => a.id === cid) },
  }
}
const player = (item, over = {}) => {
  const did = []
  const p = { kind: 'video', item, did, now: { status: 'playing', positionSec: 0 }, state: () => p.now, command: (c) => { did.push(c) }, ...over }
  return p
}

test('it announces itself, reports once it is heard, and is forgotten when turned off', async () => {
  const r = rig()
  await r.on()
  assert.equal(r.sent[0][2].kind, 'web')
  assert.deepEqual(r.states()[0], { v: 1, status: 'idle' })
  assert.equal(r.kept(), 'dev1')
  r.device.allow(false)
  assert.deepEqual(r.sent.at(-1).slice(0, 2), ['DELETE', '/remote-control/devices/dev1'])
  assert.equal(r.kept(), '')
})

test('with nothing playing a command is refused in words, and stop is nothing to do', async () => {
  const r = rig()
  await r.on()
  assert.deepEqual(await r.ask({ type: 'pause' }), { id: 'c1', ok: false, error: 'nothing' })
  assert.deepEqual(await r.ask({ type: 'stop' }), { id: 'c2', ok: true })
  r.device.close()
})

test('play says yes once the player is there, and gives it the place and tracks one after another', async () => {
  const r = rig()
  await r.on()
  const p = player('7', { command(c) { p.did.push(c); if (c.type === 'audio') p.now = { ...p.now, audio: c.audio } } })
  const answer = r.ask({ type: 'play', itemId: '7', positionSec: 90, audio: '2', subtitle: 'off' })
  await until(() => r.opened.length)
  assert.deepEqual(r.opened, [['7', 90]])
  assert.equal(r.answers().length, 0, 'not before it is there')
  r.device.register(p)
  assert.equal((await answer).ok, true)
  p.now = { status: 'playing', durationSec: 600, positionSec: 0, audio: '1', audioTracks: [{ id: '1' }, { id: '2' }], subtitle: '3' }
  r.device.changed()
  await until(() => p.did.length === 3)
  assert.deepEqual(p.did, [{ type: 'audio', audio: '2' }, { type: 'subtitle', subtitle: 'off' }, { type: 'seek', positionSec: 90 }])
  r.device.close()
})

test('a disc handed over in its film leaves its menu first', async () => {
  const r = rig()
  await r.on()
  let films = 0
  const p = player('9', { kind: 'disc', toFilm: () => { films++; p.now = { status: 'playing', positionSec: 0, durationSec: 5000 } } })
  p.now = { status: 'buffering' }
  const answer = r.ask({ type: 'play', itemId: '9', positionSec: 1200 })
  await until(() => r.opened.length)
  r.device.register(p)
  await answer
  assert.equal(films, 0, 'not while the disc opens')
  p.now = { status: 'playing', screen: 'disc-menu' }
  r.device.changed()
  await until(() => films === 1)
  r.device.changed()
  await until(() => p.did.length)
  assert.deepEqual(p.did, [{ type: 'seek', positionSec: 1200 }])
  r.device.close()
})

test('a queue steps with next and previous, goes on by itself, and ends', async () => {
  const r = rig()
  await r.on()
  const a = r.ask({ type: 'play', queue: ['1', '2'], queueIndex: 0 })
  await until(() => r.opened.length === 1)
  const first = player('1')
  const gone = r.device.register(first)
  await a
  first.now = { status: 'playing', positionSec: 60 }
  await r.ask({ type: 'previous' })
  assert.deepEqual(first.did, [{ type: 'seek', positionSec: 0 }])
  r.device.ended('1')
  assert.deepEqual(r.opened[1], ['2', 0])
  gone()
  r.device.register(player('2'))
  await until(() => r.states().at(-1).queueIndex === 1)
  assert.deepEqual(await r.ask({ type: 'next' }), { id: 'c3', ok: false, error: 'end' })
  assert.equal((await r.ask({ type: 'previous' })).ok, true)
  assert.deepEqual(r.opened[2], ['1', 0])
  r.device.close()
})

test('one title is no queue: next goes to its player, as a disc’s chapters need', async () => {
  const r = rig()
  await r.on()
  const a = r.ask({ type: 'play', itemId: '9' })
  await until(() => r.opened.length)
  const p = player('9', { kind: 'disc' })
  r.device.register(p)
  await a
  assert.equal((await r.ask({ type: 'next' })).ok, true)
  assert.deepEqual(p.did.map((c) => c.type), ['next'])
  assert.equal(r.device.isMe('dev1'), true)
  r.device.close()
})

test('something opened here by hand ends the queue a remote began', async () => {
  const r = rig()
  await r.on()
  const a = r.ask({ type: 'play', queue: ['1', '2'] })
  await until(() => r.opened.length)
  r.device.register(player('1'))
  await a
  const other = player('5')
  r.device.register(other)
  await r.ask({ type: 'next' })
  assert.deepEqual(other.did.map((c) => c.type), ['next'])
  r.device.close()
})

test('keys are pressed here, play and pause go to the player, and home is a place', async () => {
  const r = rig()
  await r.on()
  const p = player('1')
  p.now = { status: 'paused' }
  r.device.register(p)
  for (const key of ['up', 'select', 'home', 'playpause']) assert.equal((await r.ask({ type: 'navigate', key })).ok, true)
  assert.deepEqual([r.pressed, r.opened, p.did], [['ArrowUp', 'Enter'], [['home']], [{ type: 'resume' }]])
  assert.equal((await r.ask({ type: 'navigate', key: 'constructor' })).ok, false)
  r.device.close()
})

test('what a player refuses is told in its own words', async () => {
  const r = rig()
  await r.on()
  r.device.register(player('1', { command: () => { throw new Error('the disc forbids it') } }))
  assert.equal((await r.ask({ type: 'seek', bySec: 10 })).error, 'the disc forbids it')
  r.device.register(player('2', { kind: 'audio' }))
  assert.equal((await r.ask({ type: 'subtitle', subtitle: 'off' })).error, 'cant')
  r.device.close()
})

test('a hidden page with nothing playing holds no connection', async () => {
  let hidden = true
  const r = rig({ hidden: () => hidden })
  r.device.allow(true)
  assert.equal(r.sent.length, 0)
  const gone = r.device.register(player('1'))
  await until(() => r.sent.length)
  gone()
  hidden = false
  r.device.close()
})
