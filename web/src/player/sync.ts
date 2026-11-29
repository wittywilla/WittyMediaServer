// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Keeping a live picture at the same moment as everyone else's. Every segment of a channel says
// when on the air it starts (EXT-X-PROGRAM-DATE-TIME), so every player that keeps to "the server's
// time now, less three target durations" shows the same moment (the playlist's HOLD-BACK starts it
// there). These are the rules for that, apart from any player, so a watch-together feature can use
// the same ones.

// Under STILL seconds off, nothing is done; up to SEEK, the picture plays RATE faster or slower
// until it's within SETTLED (3% is too little to notice, and audio keeps its pitch); beyond
// that, or after a stall, it jumps. With these, two viewers rest within a quarter of a second
// of each other.
export const STILL = 0.12
export const SETTLED = 0.04
export const SEEK = 3
export const RATE = 0.03

export type SyncStep = { rate: number } | { seekBy: number }

// `behind`: seconds this player is behind where it should be (negative: ahead). `nudging`:
// whether it's already playing faster or slower, which carries on until it's settled.
export function syncStep(behind: number, nudging: boolean): SyncStep {
  const off = Math.abs(behind)
  if (off >= SEEK) return { seekBy: behind }
  if (off < (nudging ? SETTLED : STILL)) return { rate: 1 }
  return { rate: behind > 0 ? 1 + RATE : 1 - RATE }
}

// Live TV never jumps while it plays. A jump throws away the segment on its way (hls.js aborts it),
// so it stalls the picture, which leaves it behind again, which makes it jump again: the freeze of a
// second or so, with the sound behind, that 0.8.6 had. So a live player only catches up by playing up
// to LIVE_RATE faster or slower, which is still too little to notice, and jumps only when a real
// stall has left it LIVE_JUMP seconds or more out, where catching up by speed would take minutes.
// Back to live is the viewer's own jump and doesn't come through here.
export const LIVE_RATE = 0.05
export const LIVE_JUMP = 30

export function liveStep(behind: number, nudging: boolean, afterStall: boolean): SyncStep {
  const off = Math.abs(behind)
  if (afterStall && off >= LIVE_JUMP) return { seekBy: behind }
  if (off < (nudging ? SETTLED : STILL)) return { rate: 1 }
  const by = off >= SEEK ? LIVE_RATE : RATE
  return { rate: behind > 0 ? 1 + by : 1 - by }
}

// A live step, as the player's buffer allows it. `ahead` is how much is loaded past the clock, `segment`
// a segment's length, and `atEdge` that the player is as near the newest segment as a player goes.
//   - Faster only with more than a segment in hand: catching up mustn't run the buffer dry. Nor at the
//     edge: a stream running late can't be caught up, so everyone waits for it there, together.
//   - The jump after a stall isn't held back by a thin buffer, which a stall always leaves: that is when
//     the jump is for. At the edge there is nowhere to jump to.
export function liveMove(behind: number, nudging: boolean, afterStall: boolean, ahead: number, segment: number, atEdge: boolean): SyncStep {
  const step = liveStep(behind, nudging, afterStall)
  if (behind <= 0) return step
  if ('seekBy' in step) return atEdge ? { rate: 1 } : step
  return atEdge || ahead < segment ? { rate: 1 } : step
}

// Whether a stall still counts at the next check: until its jump is made, or the player is back
// within what speed alone catches up.
export const stallStands = (behind: number, step: SyncStep) => !('seekBy' in step) && Math.abs(behind) >= LIVE_JUMP

// How far the server's clock is ahead of this one, in ms, from timed requests: the one with the
// shortest round trip is the one least delayed on the way, so its midpoint is the best guess.
export type ClockSample = { sent: number; server: number; got: number }
export function clockOffset(samples: ClockSample[]): number {
  let best: ClockSample | null = null
  for (const s of samples) if (s.got >= s.sent && (!best || s.got - s.sent < best.got - best.sent)) best = s
  return best ? best.server - (best.sent + best.got) / 2 : 0
}
