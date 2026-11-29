// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The stall guard's rules, fed with made-up clocks and frame counts.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { freshGuard, guardStep, MAX_FIXES, STALL_SEC } from './stallGuard.ts'

const s = (t, frames, paused = false, ready = true) => ({ t, frames, paused, ready })
// Runs a list of looks through the guard and lists what it did.
function run(looks) {
  let st = freshGuard(), prev = null
  const did = []
  for (const now of looks) {
    const r = guardStep(prev, now, st)
    st = r.st
    if (r.step.kind !== 'none') did.push(`${now.t}:${r.step.kind}`)
    prev = now
  }
  return did
}

test('a picture that keeps coming is left alone', () => {
  assert.deepEqual(run([s(0, 0), s(0.25, 6), s(0.5, 12), s(0.75, 18), s(1, 24)]), [])
})

test('the clock running on with no new picture silences the sound, then seeks', () => {
  const looks = [s(0, 10)]
  for (let t = 0.25; t <= 2.5; t += 0.25) looks.push(s(t, 10))
  const did = run(looks)
  assert.equal(did[0], `${STALL_SEC}:silence`)
  assert.equal(did[1], '1.25:seek')
})

test('the sound comes back with the next picture', () => {
  assert.deepEqual(run([s(0, 10), s(0.5, 10), s(1, 10), s(1.25, 10), s(1.5, 11)]), ['1:silence', '1.25:seek', '1.5:restore'])
})

test('paused, waiting for data or the clock standing still is no stall', () => {
  assert.deepEqual(run([s(0, 10), s(1, 10, true), s(2, 10, true), s(3, 10, true)]), [])
  assert.deepEqual(run([s(0, 10), s(1, 10, false, false), s(2, 10, false, false)]), [])
  assert.deepEqual(run([s(5, 10), s(5, 10), s(5, 10), s(5, 10), s(5, 10)]), [])
})

test('a stream that stays stuck gets a few seeks, not endless ones', () => {
  const looks = [s(0, 10)]
  for (let t = 0.25; t <= 20; t += 0.25) looks.push(s(t, 10))
  assert.equal(run(looks).filter((x) => x.endsWith('seek')).length, MAX_FIXES)
})

test('a picture that comes late at tune-in, with the sound already on its way, is lined up once', async () => {
  const { guardStep, freshGuard, LATE_SEC } = await import('./stallGuard.ts')
  const at = (t, frames) => ({ t, frames, paused: false, ready: true })
  // The owner's tune-in: one frame stands still for 0.75 s while the clock (the sound) runs, then pictures come.
  let st = { ...freshGuard(), silenced: true }, prev = null, steps = []
  for (const s of [at(0, 1), at(0.25, 1), at(0.5, 1), at(0.75, 1), at(1, 8), at(1.25, 14), at(1.5, 20)]) {
    const r = guardStep(prev, s, st); st = r.st; prev = s; steps.push(r.step.kind)
  }
  assert.ok(0.75 >= LATE_SEC)
  assert.deepEqual(steps, ['none', 'none', 'none', 'none', 'seek', 'restore', 'none'], 'a seek when the picture comes, then the sound')
  // Pictures from the start: nothing is done.
  st = freshGuard(); prev = null; steps = []
  for (const s of [at(0, 1), at(0.25, 7), at(0.5, 13)]) { const r = guardStep(prev, s, st); st = r.st; prev = s; steps.push(r.step.kind) }
  assert.deepEqual(steps, ['none', 'none', 'none'])
  // Once a stream: a slideshow's next still isn't chased.
  st = { ...freshGuard(), lined: true }; prev = at(10, 50)
  let r = guardStep(prev, at(10.5, 50), st); r = guardStep(at(10.5, 50), at(11, 51), r.st)
  assert.equal(r.step.kind, 'none')
})
