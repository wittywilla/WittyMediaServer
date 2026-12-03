// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The live A/V suite's rules (analyse.mjs) on made-up recordings: what the owner saw fails them, and a clean
// tune-in passes.   node --test scripts/test/liveav/analyse.test.mjs
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { analyse, analyseStep, pairs, stillRuns } from './analyse.mjs'

const FRAME = 1000 / 60
const PERIOD = 1700

// A recording: the stream arrives at `attach`, pictures from `first`, the first `held` ms of them the same picture
// shown again, then moving; the sound from `sound`; flashes every 1.7 s from the card's start, their beeps `offset`
// ms after them (negative: before).
function recording({ attach = 1000, first = 1100, held = 0, sound = 1100, offset = 0, end = 20000, stillAt = null, stillMs = 0 } = {}) {
  const frames = [], beeps = [], samples = []
  for (let t = first; t < end; t += FRAME) {
    const still = t - first < held || (stillAt != null && t >= stillAt && t < stillAt + stillMs)
    const card = t - first // the card's own time
    const lit = !still && card % PERIOD < 80
    frames.push({ at: t, y: lit ? 235 : 16, mv: still ? 2 : 80 })
  }
  // Each beep `offset` from the picture that shows its flash.
  frames.forEach((f, i) => { if (f.y > 200 && (i === 0 || frames[i - 1].y < 200) && f.at >= sound) beeps.push(f.at + offset) })
  for (let t = attach; t < end; t += 250) samples.push({ at: t, t: Math.max(0, (t - sound) / 1000), p: false, m: false })
  return { frames, beeps, sound: [sound], samples, ev: [{ at: attach, kind: 'sourcebuffer' }], marks: [] }
}

test('a clean tune-in passes', () => {
  const s = analyseStep(recording(), 0, Infinity, 0)
  assert.deepEqual(s.fails, [])
  assert.ok(s.frozenWithSoundMs < 50, `frozen ${s.frozenWithSoundMs}`)
  assert.ok(s.av.pairs >= 8)
})

test("the owner's tune-in fails: the first picture held 2 s with the sound running", () => {
  const s = analyseStep(recording({ held: 2000 }), 0, Infinity, 0)
  assert.ok(s.frozenWithSoundMs >= 1900, `frozen ${s.frozenWithSoundMs}`)
  assert.match(s.fails.join(), /stood still for \d+ ms while the sound played/)
})

test('a held first picture before any sound is no fault (picture first, sound joins in step)', () => {
  const s = analyseStep(recording({ held: 150, sound: 1300 }), 0, Infinity, 0)
  assert.deepEqual(s.fails, [])
})

test('sound behind by 3 s fails; sound within the limits passes', () => {
  // A whole 1.7 s period off would pair with the wrong beep: 3 s off reads as 3000 - 1700 = 1300 ms, never in range.
  const off = analyseStep(recording({ offset: 300 }), 0, Infinity, 0)
  assert.match(off.fails.join(), /sound behind the picture by 300 ms/)
  const ahead = analyseStep(recording({ offset: -60 }), 0, Infinity, 0)
  assert.match(ahead.fails.join(), /sound ahead of the picture by 60 ms/)
  assert.deepEqual(analyseStep(recording({ offset: 100 }), 0, Infinity, 0).fails, [])
  assert.deepEqual(analyseStep(recording({ offset: -40 }), 0, Infinity, 0).fails, [])
})

test('the reference offset is taken off', () => {
  assert.deepEqual(analyseStep(recording({ offset: 290 }), 0, Infinity, 200).fails, [])
})

test('a picture standing still later on, with the sound running, fails', () => {
  const s = analyseStep(recording({ stillAt: 9000, stillMs: 700 }), 0, Infinity, 0)
  assert.equal(s.stills.length, 1)
  assert.match(s.fails.join(), /stood still for \d+ ms while the sound played, 8\.\d s in/)
})

test('pairs matches each flash with its own beep, not the next one', () => {
  const frames = [{ at: 1000, y: 235 }, { at: 1100, y: 16 }, { at: 2700, y: 235 }]
  assert.deepEqual(pairs(frames, [1040, 2690]).map((p) => p.d), [40, -10])
  assert.deepEqual(pairs(frames, [3500]).map((p) => p.d), [800 - 0].filter(() => false)) // 800 ms away: no pair
})

test('stillRuns only counts a picture standing still while the clock runs with sound', () => {
  const frames = [{ at: 0, mv: 80 }, { at: 100, mv: 1 }, { at: 600, mv: 80 }]
  const paused = [{ at: 0, t: 1, p: true, m: false }, { at: 600, t: 1, p: true, m: false }]
  assert.equal(stillRuns(frames, paused, 0).length, 0)
  const playing = [{ at: 0, t: 1, p: false, m: false }, { at: 300, t: 1.3, p: false, m: false }, { at: 600, t: 1.6, p: false, m: false }]
  assert.equal(stillRuns(frames, playing, 0).length, 1)
})

test('analyse takes the reference step as the measuring path and fails the run on a bad step', () => {
  const ref = recording({ attach: 0, first: 0, offset: 90, end: 15000 })
  const live = recording({ attach: 20000, first: 26000, held: 1500, offset: 90, end: 50000, sound: 26000 })
  const tm = { frames: [...ref.frames, ...live.frames], beeps: [...ref.beeps, ...live.beeps], sound: [0, 26000], samples: live.samples, ev: [{ at: 0, kind: 'x' }, ...live.ev], marks: [] }
  const a = analyse({ browser: 'x', steps: [{ step: 'ref', kind: 'ref', t0: 0 }, { step: 'tun-1', kind: 'cold', t0: 19000 }], tm })
  assert.equal(a.baseMs, 90)
  assert.equal(a.ok, false)
  assert.deepEqual(a.steps[0].fails, [])
  assert.match(a.steps[1].fails.join(), /stood still/)
})
