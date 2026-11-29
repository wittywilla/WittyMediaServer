// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The rules that read the A/V meter's measurements (avmeter.mjs), fed with made-up pairs and samples.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { fastOffset, liveSync, liveSyncFails, median, stills } from './avmeter.mjs'

// A pair every 2 s for `secs`, offset by the meter's own delay plus what `f` says at that moment.
const pairs = (secs, f = () => 0, delay = 70) => Array.from({ length: secs / 2 }, (_, i) => ({ at: i * 2000 + 500, d: delay + f(i * 2000 + 500) }))

test('median', () => {
  assert.equal(median([3, 1, 2]), 2)
  assert.ok(Number.isNaN(median([])))
})

test('in step: measured against its own steady offset, not zero', () => {
  const s = liveSync(pairs(600))
  assert.equal(s.steadyMedianMs, 70)
  assert.equal(s.within, 1)
  assert.equal(s.worstMs, 0)
  assert.equal(s.tuneInMs, 0)
  assert.deepEqual(liveSyncFails(s, 600), [])
})

test('the owner’s tune-in: a picture standing still while the sound started', () => {
  // Out of step for the first 6 s, then lined up: the tune-in shows as sound ahead. (Out of step for good is
  // the same offset throughout, which no offset check can tell from the meter's own delay: stills() below sees
  // the picture standing while the sound starts.)
  const s = liveSync(pairs(600, (at) => (at < 6000 ? -600 : 0)))
  assert.equal(s.tuneInMs, -600)
  assert.match(liveSyncFails(s, 600).join(), /at tune-in the sound was 600 ms ahead of the picture/)
  // Lined up within a second or two of the start, as stallGuard.ts's one seek does: in step.
  assert.deepEqual(liveSyncFails(liveSync(pairs(600, (at) => (at < 2000 ? -600 : 0))), 600), [])
})

test('drift after tune-in fails once more than 5% are out', () => {
  // 10 of 290 steady pairs (from 20 s on) 120 ms out: 96.6% within, a pass. 20 of them: 93%, a fail.
  const some = liveSync(pairs(600, (at) => (at > 100000 && at < 120000 ? 120 : 0)))
  assert.ok(some.within > 0.95, String(some.within))
  assert.deepEqual(liveSyncFails(some, 600), [])
  const more = liveSync(pairs(600, (at) => (at > 100000 && at < 140000 ? 120 : 0)))
  assert.ok(more.within < 0.95)
  assert.match(liveSyncFails(more, 600).join(), /within 80 ms on only 93% of 290 flashes \(worst 120 ms\)/)
})

test('too few pairs to tell is a failure, not a pass', () => {
  const s = liveSync(pairs(600).filter((_, i) => i % 5 === 0))
  assert.match(liveSyncFails(s, 600).join(), /only \d+ flashes paired/)
  assert.match(liveSyncFails(liveSync([]), 600).join(), /only 0 flashes paired/)
})

test('a picture standing still while the clock moves on', () => {
  // 100 ms samples at 25 fps: four new frames each, except for 0.8 s from 1 s where the frames stop.
  const s = []
  let f = 0
  for (let at = 0; at <= 5000; at += 100) {
    if (!(at > 1000 && at <= 1800)) f += 4
    s.push({ at, t: at / 1000, f, p: false })
  }
  assert.deepEqual(stills(s), [{ at: 1000, ms: 800 }])
  // Paused, or a freeze where the clock stands too: not a still picture with sound (the freeze check's).
  const paused = s.map((x) => (x.at > 1000 && x.at <= 1800 ? { ...x, p: true } : x))
  assert.deepEqual(stills(paused), [])
  const frozen = s.map((x) => (x.at > 1000 && x.at <= 1800 ? { ...x, t: 1 } : x))
  assert.deepEqual(stills(frozen), [])
  // Shorter than the limit: a slow frame, not a still.
  const short = []
  f = 0
  for (let at = 0; at <= 3000; at += 100) {
    if (!(at > 1000 && at <= 1200)) f += 4
    short.push({ at, t: at / 1000, f, p: false })
  }
  assert.deepEqual(stills(short), [])
})

test('a reading at a speed is judged against the nearest 1× control', () => {
  // The rig's case: first 1× at -11 ms, a fresh 1× later at +77 (-11 + 88); a reading at +86 is 9 ms from the latter.
  assert.equal(fastOffset(86, [-11, 77]), 9)
  assert.equal(fastOffset(20, [-11, 77]), 31)
  // Out against both: out.
  assert.equal(fastOffset(200, [-11, 77]), 123)
  assert.equal(fastOffset(-150, [-11, 77]), -139)
  // No control, or no reading: can't tell (the caller fails it).
  assert.ok(Number.isNaN(fastOffset(10, [NaN])))
  assert.ok(Number.isNaN(fastOffset(NaN, [0])))
  assert.equal(fastOffset(30, [NaN, 0]), 30)
})
