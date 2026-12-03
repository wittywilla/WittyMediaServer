// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Reads what the meter (meter.js) recorded through a rig run (rig.mjs), step by step, and holds each step to what a
// person notices (README.md):
//   - a picture standing still while the sound plays: no more than STILL_MS, at tune-in or after;
//   - sound against picture, from each flash and its beep: within SOUND_AHEAD_MS ahead and SOUND_BEHIND_MS behind
//     (EBU R37's detectability), against the same browser's reference clip, over every three flashes in a row;
//   - no stall (no new picture) of STALL_MS or more once playing, and the first picture within FIRST_MS of the
//     stream arriving.
// Numbers are kept as measured; `fails` says what broke a rule, in words.

export const MOVED = 30
export const LIT = 120
export const DARK = 60
export const STILL_MS = 200
export const SOUND_AHEAD_MS = 45
export const SOUND_BEHIND_MS = 125
export const STALL_MS = 1000
export const FIRST_MS = 2000
export const PAIR_MS = 800 // flashes are 1.7 s apart: a beep within this of a flash is its own

const med = (a) => { const s = [...a].sort((x, y) => x - y); return s.length ? s[Math.floor(s.length / 2)] : null }
const r = (x) => (x == null || !Number.isFinite(x) ? null : Math.round(x))
const moved = (f) => f.mv >= MOVED

// pairs finds each flash's onset among the pictures and the beep nearest it: { at (ms, page clock), d (beep minus
// flash, ms: positive is sound behind) }.
export function pairs(frames, beeps) {
  const out = []
  let lit = false
  for (const f of frames) {
    if (f.y > LIT && !lit) {
      lit = true
      let best = null
      for (const b of beeps) { const d = b - f.at; if (Math.abs(d) < PAIR_MS && (best == null || Math.abs(d) < Math.abs(best))) best = d }
      if (best != null) out.push({ at: f.at, d: best })
    } else if (f.y < DARK) lit = false
  }
  return out
}

// stillRuns: stretches of STILL_MS or more after `from` where no picture changed (the same one shown again, or none
// shown) while the clock ran with the sound on. samples say when the clock ran.
export function stillRuns(frames, samples, from, ms = STILL_MS) {
  const running = (a, b) => {
    const s = samples.filter((x) => x.at >= a && x.at <= b)
    if (s.length < 2) return false
    return !s.some((x) => x.p) && s.every((x) => !x.m) && s.at(-1).t - s[0].t > 0.05
  }
  const out = []
  let last = null // the last picture that changed
  for (const f of frames) {
    if (f.at < from) continue
    if (last == null) { last = f; continue }
    if (moved(f)) {
      if (f.at - last.at >= ms && running(last.at, f.at)) out.push({ at: last.at, ms: f.at - last.at })
      last = f
    }
  }
  return out
}

export function analyseStep(tm, t0, t1, base) {
  const attach = tm.ev.find((e) => e.kind === 'sourcebuffer' && e.at >= t0 && e.at < t1)?.at
  const from = attach ?? t0
  const frames = tm.frames.filter((f) => f.at >= from && f.at < t1 && !f.err)
  const samples = tm.samples.filter((s) => s.at >= from && s.at < t1)
  const beeps = tm.beeps.filter((b) => b >= from - PAIR_MS && b < t1)
  const first = frames[0]
  const moving = frames.find((f, i) => i > 0 && moved(f))
  let clock = null
  for (let k = 1; k < samples.length; k++) if (!samples[k].p && !samples[k].m && samples[k].t > samples[k - 1].t) { clock = samples[k - 1].at; break }
  const heard = tm.sound.find((b) => b >= from && b < t1) ?? beeps.find((b) => b >= from)
  const sound = clock != null && heard != null ? Math.min(clock, heard) : (clock ?? heard ?? null)
  // At tune-in: from when the sound starts (or the first picture, if later) to the first picture that moves.
  const frozenWithSound = moving && sound != null && first ? Math.max(0, moving.at - Math.max(sound, first.at)) : null
  const later = moving ? stillRuns(frames, samples, moving.at) : []
  const gaps = []
  for (let k = 1; k < frames.length; k++) if (moving && frames[k - 1].at >= moving.at && frames[k].at - frames[k - 1].at >= STALL_MS) gaps.push({ at: frames[k - 1].at - from, ms: frames[k].at - frames[k - 1].at })
  const ps = pairs(frames, beeps).map((p) => ({ at: p.at, d: p.d - (base ?? 0) }))
  // Every three flashes in a row, their median.
  const windows = []
  for (let k = 0; k + 3 <= ps.length; k++) windows.push({ at: ps[k].at, d: med(ps.slice(k, k + 3).map((p) => p.d)) })
  const out = windows.filter((w) => w.d < -SOUND_AHEAD_MS || w.d > SOUND_BEHIND_MS)
  const fails = []
  if (!first) fails.push('no picture at all')
  else if (!moving) fails.push('the picture never moved')
  if (frozenWithSound != null && frozenWithSound > STILL_MS) fails.push(`at tune-in a picture stood still for ${r(frozenWithSound)} ms while the sound played`)
  for (const s of later) fails.push(`a picture stood still for ${r(s.ms)} ms while the sound played, ${((s.at - from) / 1000).toFixed(1)} s in`)
  for (const g of gaps) fails.push(`no new picture for ${r(g.ms)} ms, ${(g.at / 1000).toFixed(1)} s in`)
  if (attach != null && first && first.at - attach > FIRST_MS) fails.push(`the first picture came ${r(first.at - attach)} ms after the stream arrived`)
  if (ps.length < 3 && frames.length > 0 && (t1 === Infinity ? 0 : t1 - from) > 12000) fails.push(`only ${ps.length} flashes matched their beeps`)
  for (const w of out.slice(0, 5)) fails.push(`sound ${w.d < 0 ? 'ahead of' : 'behind'} the picture by ${Math.abs(r(w.d))} ms, ${((w.at - from) / 1000).toFixed(1)} s in`)
  return {
    attachMs: attach != null ? r(attach - t0) : null,
    firstPictureMs: first ? r(first.at - t0) : null,
    firstMovingMs: moving ? r(moving.at - t0) : null,
    soundMs: sound != null ? r(sound - t0) : null,
    frozenWithSoundMs: r(frozenWithSound),
    stills: later.map((s) => ({ atMs: r(s.at - from), ms: r(s.ms) })),
    gaps: gaps.map((g) => ({ atMs: r(g.at), ms: r(g.ms) })),
    av: {
      pairs: ps.length,
      first10s: r(med(ps.filter((p) => p.at - from < 10000 + (moving ? moving.at - from : 0)).map((p) => p.d))),
      median: r(med(ps.map((p) => p.d))),
      last: r(med(ps.slice(-5).map((p) => p.d))),
      min: ps.length ? r(Math.min(...ps.map((p) => p.d))) : null,
      max: ps.length ? r(Math.max(...ps.map((p) => p.d))) : null,
    },
    seeks: tm.ev.filter((e) => e.kind === 'seek' && e.at >= from && e.at < t1).length,
    rates: [...new Set(tm.ev.filter((e) => e.kind === 'rate' && e.at >= from && e.at < t1).map((e) => e.to))],
    dropped: samples.at(-1)?.d ?? null,
    fails,
  }
}

// analyse: every step of a run. The reference clip's offset (a step of kind "ref") is the measuring path's own delay,
// taken off every other step's.
export function analyse(res) {
  const tm = res.tm
  const at = (i) => res.steps[i + 1]?.t0 ?? Infinity
  let base = res.baseMs ?? null
  res.steps.forEach((st, i) => {
    if (st.kind === 'ref') base = med(pairs(tm.frames.filter((f) => f.at >= st.t0 && f.at < at(i)), tm.beeps).map((p) => p.d))
  })
  const steps = res.steps.map((st, i) => ({ step: st.step, kind: st.kind, ...analyseStep(tm, st.t0, at(i), st.kind === 'ref' ? 0 : base) }))
  for (const s of steps) if (s.kind === 'ref') s.fails = s.av.pairs < 3 ? ['the reference clip: too few flashes matched their beeps'] : []
  return { browser: res.browser, layout: res.phone ? 'phone' : 'desktop', link: res.throttle ? '5 Mbit/s, 50 ms' : 'fast', baseMs: r(base), steps, ok: steps.every((s) => s.fails.length === 0) }
}
