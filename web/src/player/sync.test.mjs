// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The live sync rules, fed with made-up drifts and clocks.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { clockOffset, LIVE_JUMP, LIVE_RATE, liveStep, RATE, SEEK, SETTLED, STILL, syncStep } from './sync.ts'

test('a small drift is left alone, small enough for two viewers to be within a quarter second', () => {
  assert.deepEqual(syncStep(0.1, false), { rate: 1 })
  assert.deepEqual(syncStep(-0.11, false), { rate: 1 })
  assert.ok(2 * STILL < 0.25)
})

test('a medium drift plays a little faster when behind and slower when ahead', () => {
  assert.deepEqual(syncStep(1.2, false), { rate: 1 + RATE })
  assert.deepEqual(syncStep(-2, false), { rate: 1 - RATE })
})

test('catching up carries on until it has settled, then stops', () => {
  assert.deepEqual(syncStep(0.1, true), { rate: 1 + RATE })
  assert.deepEqual(syncStep(0.03, true), { rate: 1 })
  // One check's worth of catching up (2 s at the changed rate) can't jump over the settled band.
  assert.ok(2 * RATE < 2 * SETTLED)
})

test('a large drift, or a stall, jumps straight there', () => {
  assert.deepEqual(syncStep(SEEK, false), { seekBy: SEEK })
  assert.deepEqual(syncStep(-7.5, true), { seekBy: -7.5 })
})

test('the clock offset comes from the quickest round trip', () => {
  // The server is 5 s ahead. The slow sample was held up on the way back, which would make it
  // look less far ahead than it is.
  const samples = [
    { sent: 1000, server: 6060, got: 1120 },
    { sent: 2000, server: 7010, got: 2020 },
    { sent: 3000, server: 8010, got: 3600 },
  ]
  assert.equal(clockOffset(samples), 5000)
  assert.equal(clockOffset([]), 0)
  assert.equal(clockOffset([{ sent: 10, server: 99, got: 5 }]), 0) // a clock that went back is no use
})

test('live never jumps while it plays: it plays a little faster or slower, however far out', () => {
  for (const behind of [0.5, SEEK, 7.5, LIVE_JUMP + 5, -4, -(LIVE_JUMP + 5)]) {
    const step = liveStep(behind, false, false)
    assert.ok('rate' in step, `jumped at ${behind}`)
    assert.ok(Math.abs(step.rate - 1) <= LIVE_RATE + 1e-9, `${step.rate} at ${behind}`)
  }
  assert.deepEqual(liveStep(1.2, false, false), { rate: 1 + RATE })
  assert.deepEqual(liveStep(SEEK, false, false), { rate: 1 + LIVE_RATE })
  assert.deepEqual(liveStep(0.1, false, false), { rate: 1 })
  assert.ok(LIVE_RATE <= 0.05, 'too little to notice')
})

test('live jumps only after a real stall left it far out', () => {
  assert.deepEqual(liveStep(8, false, true), { rate: 1 + LIVE_RATE })
  assert.deepEqual(liveStep(LIVE_JUMP + 2, false, true), { seekBy: LIVE_JUMP + 2 })
})

test('a live step as the buffer allows: no speeding up on a thin buffer or at the edge', async () => {
  const { liveMove } = await import('./sync.ts')
  assert.deepEqual(liveMove(5, false, false, 1, 2, false), { rate: 1 }, 'under a segment in hand')
  assert.deepEqual(liveMove(5, false, false, 6, 2, true), { rate: 1 }, 'at the edge: the stream is late, not the player')
  assert.deepEqual(liveMove(5, false, false, 6, 2, false), { rate: 1 + LIVE_RATE })
  // Ahead of where it should be: slower needs no buffer.
  assert.deepEqual(liveMove(-5, false, false, 0.5, 2, false), { rate: 1 - LIVE_RATE })
})

test('the jump after a stall is made on the thin buffer a stall leaves, and kept until it can be', async () => {
  const { liveMove, stallStands } = await import('./sync.ts')
  // 0.8.7's first cut dropped the jump here: a stall always leaves under a segment in hand.
  const jump = liveMove(LIVE_JUMP + 5, false, true, 0.3, 2, false)
  assert.deepEqual(jump, { seekBy: LIVE_JUMP + 5 })
  assert.equal(stallStands(LIVE_JUMP + 5, jump), false, 'made: the stall is spent')
  // At the edge there is nowhere to jump to: it waits, and the stall still counts.
  const held = liveMove(LIVE_JUMP + 5, false, true, 0.3, 2, true)
  assert.deepEqual(held, { rate: 1 })
  assert.equal(stallStands(LIVE_JUMP + 5, held), true)
  // Back within what speed catches up: the stall is forgotten, and no jump comes later out of nowhere.
  assert.equal(stallStands(8, liveMove(8, false, true, 6, 2, false)), false)
  assert.deepEqual(liveMove(LIVE_JUMP + 5, false, false, 6, 2, false), { rate: 1 + LIVE_RATE }, 'never without a stall')
})
