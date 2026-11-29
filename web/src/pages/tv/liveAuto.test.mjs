// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Live TV's Auto quality, fed with fragments as a 5 Mbit/s peer-to-peer link gave them (measured on the
// 0.8.6 image at 2 CPUs: 2-second segments of 1.2 to 1.6 MB, each taking about 2.2 s to come).
import { test } from 'node:test'
import assert from 'node:assert/strict'

// The steps are kept in the browser's storage: a stand-in for it.
const store = new Map()
globalThis.localStorage = { getItem: (k) => (store.has(k) ? store.get(k) : null), setItem: (k, v) => { store.set(k, String(v)) }, removeItem: (k) => { store.delete(k) } }

const { autoChoice, autoStep, autoWhy, currentStep, LADDER, lastLink, linkOf, noteLink, PEER_START, rates, saveStep, savedStep, startStep, stepChoice, UP_AFTER_SEC } = await import('./liveAuto.ts')

const frag = (mb, sec, loadMs) => ({ bytes: mb * 1024 * 1024, durationSec: sec, loadMs })
const LAST = LADDER.length - 1

test('a step is the choice the server reads', () => {
  assert.equal(stepChoice(0), '')
  assert.equal(stepChoice(PEER_START), 'h720-b3000')
  assert.equal(stepChoice(99), `h${LADDER.at(-1).height}-b${LADDER.at(-1).kbps}`)
  assert.equal(stepChoice(NaN), '')
  assert.equal(stepChoice(-3), '')
})

test('the link is how the device reaches the server', () => {
  assert.equal(linkOf('http', false, true), 'home')
  assert.equal(linkOf('https', true, false), 'away')
  assert.equal(linkOf('proxy', true, false), 'away')
  assert.equal(linkOf('p2p', true, false), 'p2p')
  assert.equal(linkOf('p2p-relay', true, false), 'relay')
  // Peer to peer across the home network is the home's link, whatever the server counts it as for access.
  assert.equal(linkOf('p2p', true, true), 'home')
  assert.equal(linkOf('', false, false), 'home', 'an older server says nothing')
})

test('peer to peer from away starts lower, unless this device has learned better', () => {
  assert.equal(startStep(null, 'home'), 0)
  assert.equal(startStep(null, 'away'), 0)
  assert.equal(startStep(null, 'p2p'), PEER_START)
  assert.equal(startStep(null, 'relay'), PEER_START)
  assert.equal(startStep(1, 'p2p'), 1)
  assert.equal(startStep(99, 'p2p'), PEER_START, 'a step that is not on the ladder is not one')
})

test('a stream faster than the link goes straight to the step the link carries (the owner\'s 5 Mbit/s case)', () => {
  const frags = [frag(1.4, 2, 2300), frag(1.3, 2, 2250), frag(1.5, 2, 2500)]
  const r = rates(frags)
  assert.ok(r.stream > 5e6 && r.link < 5e6, JSON.stringify(r))
  // 80% of about 5 Mbit/s carries 720p at 3 Mbit/s, not 1080p at 6: one change, not two.
  assert.equal(autoStep(0, { frags, stalls: 0, sinceChangeSec: 10 }), PEER_START)
  assert.equal(autoWhy(0, PEER_START, { frags, stalls: 0, sinceChangeSec: 10 }), 'the link')
  // A link that carries nothing on the ladder gets the bottom step, and stays there.
  const thin = [frag(0.3, 2, 6000), frag(0.3, 2, 6000), frag(0.3, 2, 6000)]
  assert.equal(autoStep(0, { frags: thin, stalls: 3, sinceChangeSec: 10 }), LAST)
  assert.equal(autoStep(LAST, { frags: thin, stalls: 5, sinceChangeSec: 10 }), LAST)
})

test('a stream well within the link is kept, and stalls step down one whatever the numbers', () => {
  const ok = [frag(0.7, 2, 300), frag(0.7, 2, 320), frag(0.7, 2, 310)]
  assert.equal(autoStep(PEER_START, { frags: ok, stalls: 0, sinceChangeSec: 10 }), PEER_START)
  assert.equal(autoStep(PEER_START, { frags: ok, stalls: 2, sinceChangeSec: 10 }), PEER_START + 1)
  assert.equal(autoWhy(PEER_START, PEER_START + 1, { frags: ok, stalls: 2, sinceChangeSec: 10 }), 'stalls')
  assert.equal(autoStep(0, { frags: [frag(1, 2, 100)], stalls: 0, sinceChangeSec: 0 }), 0, 'too few fragments to tell')
})

test('up only with plenty of room, after a while, straight to the best step there is room for', () => {
  const fast = [frag(0.7, 2, 50), frag(0.7, 2, 50), frag(0.7, 2, 50)] // about 117 Mbit/s
  assert.equal(autoStep(PEER_START, { frags: fast, stalls: 0, sinceChangeSec: 10 }), PEER_START)
  assert.equal(autoStep(PEER_START, { frags: fast, stalls: 0, sinceChangeSec: UP_AFTER_SEC }), 0)
  assert.equal(autoStep(PEER_START, { frags: fast, stalls: 1, sinceChangeSec: UP_AFTER_SEC }), PEER_START, 'not after a stall')
  // About 19 Mbit/s: room for 1080p at 6 (15 needed), not for a channel as it comes (30 needed).
  const some = [frag(0.7, 2, 300), frag(0.7, 2, 300), frag(0.7, 2, 300)]
  assert.equal(autoStep(PEER_START, { frags: some, stalls: 0, sinceChangeSec: UP_AFTER_SEC }), 1)
  // The owner's 5 Mbit/s never has the room: it stays where it plays.
  const owner = [frag(0.7, 2, 1200), frag(0.7, 2, 1200), frag(0.7, 2, 1200)]
  assert.equal(autoStep(PEER_START, { frags: owner, stalls: 0, sinceChangeSec: 600 }), PEER_START)
})

test('never up to a step the server\'s limit would make the same stream', () => {
  const fast = [frag(0.7, 2, 50), frag(0.7, 2, 50), frag(0.7, 2, 50)]
  const look = { frags: fast, stalls: 0, sinceChangeSec: UP_AFTER_SEC }
  // Limited to 720p and 3 Mbit/s away from home: the step it's on is all there is.
  assert.equal(autoStep(PEER_START, look, { maxHeight: 720, maxKbps: 3000 }), PEER_START)
  // Limited to 4 Mbit/s: no cap gets 4 rather than 3, and from there nothing is more.
  assert.equal(autoStep(PEER_START, look, { maxHeight: 0, maxKbps: 4000 }), 0)
  assert.equal(autoStep(0, look, { maxHeight: 0, maxKbps: 4000 }), 0)
  // A lower step than the limit still climbs to it.
  assert.equal(autoStep(LAST, look, { maxHeight: 720, maxKbps: 3000 }), 0)
  assert.equal(autoStep(3, look, { maxHeight: 720, maxKbps: 3000 }), 0)
})

test('each link keeps its own step: home and away never undo each other', () => {
  store.clear()
  assert.equal(savedStep('p2p'), null)
  assert.equal(lastLink(), 'home')
  assert.equal(autoChoice(), '', 'a new device at home asks for the channel as it comes')
  noteLink('p2p')
  assert.equal(currentStep(), PEER_START)
  assert.equal(autoChoice(), 'h720-b3000')
  saveStep('p2p', 3)
  assert.equal(autoChoice(), 'h540-b1500')
  // Home again: its own step, not the one learned away.
  noteLink('home')
  assert.equal(autoChoice(), '')
  saveStep('home', 1)
  noteLink('p2p')
  assert.equal(savedStep('p2p'), 3)
  assert.equal(savedStep('home'), 1)
})

test('what was kept by an earlier build, or spoiled, is read as nothing', () => {
  store.clear()
  store.set('wms.tv.auto', '2')
  assert.equal(savedStep('p2p'), null)
  store.set('wms.tv.auto', '{"p2p":"x","home":9,"relay":1.5}')
  assert.equal(savedStep('p2p'), null)
  assert.equal(savedStep('home'), null)
  assert.equal(savedStep('relay'), null)
  store.set('wms.tv.auto', 'not json')
  assert.equal(savedStep('p2p'), null)
  saveStep('p2p', 2)
  assert.equal(savedStep('p2p'), 2)
  store.set('wms.tv.link', 'somewhere')
  assert.equal(lastLink(), 'home')
})
