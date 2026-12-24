// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { skipStart, skipStep } from './autoSkip.ts'

const off = { intros: false, recaps: false, credits: false, adverts: false, previews: false, others: false, asFileSays: true }
const intro = { kind: 'intro', startMs: 10_000, endMs: 40_000, action: 'button' }
const where = { duration: 600, hasNext: false, party: 'none' }
const run = (segments, prefs, places, w = where) => {
  let state = skipStart()
  const acts = []
  for (const now of places) { const r = skipStep(state, segments, prefs, now, w); state = r.state; if (r.act) acts.push(r.act) }
  return acts
}

test('nothing is skipped unless asked for', () => {
  assert.deepEqual(run([intro], off, [9, 10, 11]), [])
})

test('a part is skipped once when playing runs into it, and plays after an undo', () => {
  const acts = run([intro], { ...off, intros: true }, [9, 10, 40, 10, 11, 12])
  assert.equal(acts.length, 1)
  assert.deepEqual([acts[0].from, acts[0].to], [10, 40])
})

test('what the file says, only while the profile goes by it', () => {
  const s = [{ ...intro, action: 'auto' }]
  assert.equal(run(s, off, [9, 10]).length, 1)
  assert.equal(run(s, { ...off, asFileSays: false }, [9, 10]).length, 0)
})

test('seeking back into a part plays it; seeking forward into it skips once playing carries on', () => {
  const on = { ...off, intros: true }
  assert.equal(run([intro], on, [60, 20, 21, 22]).length, 0)
  assert.equal(run([intro], on, [1, 20, 21]).length, 1)
})

test('credits go on to the next episode, not in a party, and stay without one', () => {
  const credits = [{ kind: 'credits', startMs: 560_000, endMs: 600_000 }]
  const on = { ...off, credits: true }
  assert.equal(run(credits, on, [559, 560], { ...where, hasNext: true })[0].next, true)
  assert.equal(run(credits, on, [559, 560], { ...where, hasNext: true, party: 'control' }).length, 0)
  assert.equal(run(credits, on, [559, 560]).length, 0)
  const scene = [...credits, { kind: 'postcredits', startMs: 590_000, endMs: 600_000 }]
  assert.equal(run(scene, on, [559, 560])[0].to, 590)
})
