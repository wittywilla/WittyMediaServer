// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The A/V meter the sync checks put in the player's page (test-avsync.mjs for films, scripts/smoke/livewatch.mjs
// for live TV), and the rules that read what it measured.
//
// The clips flash the middle of the picture white and beep at the same instant every 2 seconds. In the page the
// flash's onset is read from the picture every 4 ms and the beep's from the element's sound through Web Audio,
// both on the page's clock. Each flash is paired with the nearest beep; the offset is beep minus flash, so a
// positive one is sound after picture. The measuring path has a delay of its own (sound buffers, polling), so
// the checks compare offsets with each other, never with zero.

// METER, run in the page, defines window.__avInstall(video), which starts measuring that element (once), and
// window.__avPairs(since, window), the pairs since a moment of the page's clock: [{ at, d }], at the flash, d
// the offset in ms, only where a beep came within `window` ms of it.
export const METER = `(() => {
  if (window.__avInstall) return true
  const av = window.__av = { beeps: [], flashes: [] }
  const seen = new WeakSet()
  window.__avInstall = (v) => {
    if (!v || seen.has(v)) return false
    seen.add(v)
    v.muted = false; v.volume = 1
    const ctx = new AudioContext(); ctx.resume()
    const src = ctx.createMediaElementSource(v)
    const sp = ctx.createScriptProcessor(1024, 2, 2)
    const g = ctx.createGain(); g.gain.value = 0
    src.connect(sp); sp.connect(g); g.connect(ctx.destination)
    let on = false, quiet = 0
    sp.onaudioprocess = (e) => {
      const ch = e.inputBuffer.getChannelData(0)
      for (let k = 0; k < ch.length; k++) {
        const a = Math.abs(ch[k])
        if (!on && a > 0.2) {
          on = true; quiet = 0
          const ts = ctx.getOutputTimestamp()
          av.beeps.push(ts.performanceTime + (e.playbackTime + k / ctx.sampleRate - ts.contextTime) * 1000)
        } else if (on) { if (a < 0.05) { if (++quiet > 4800) { on = false; quiet = 0 } } else quiet = 0 }
      }
    }
    const c = document.createElement('canvas'); c.width = 16; c.height = 9
    const cx = c.getContext('2d', { willReadFrequently: true })
    let lit = false
    setInterval(() => {
      if (v.paused || v.readyState < 2) return
      cx.drawImage(v, 0, 0, 16, 9)
      const d = cx.getImageData(6, 3, 4, 3).data
      let s = 0; for (let i = 0; i < d.length; i += 4) s += d[i]; s /= d.length / 4
      if (s > 180 && !lit) { lit = true; av.flashes.push({ at: performance.now(), rate: v.playbackRate }) } else if (s < 60) lit = false
    }, 4)
    return true
  }
  window.__avPairs = (since, win = 400) => av.flashes.filter((f) => f.at >= since).map((f) => {
    let best = null
    for (const b of av.beeps) { const d = b - f.at; if (Math.abs(d) < win && (best == null || Math.abs(d) < Math.abs(best))) best = d }
    return best == null ? null : { at: f.at, d: best }
  }).filter((p) => p)
  window.__avSince = (since) => window.__avPairs(since).map((p) => p.d)
  return true
})()`

export const median = (a) => {
  const s = [...a].sort((x, y) => x - y)
  return s.length ? s[Math.floor(s.length / 2)] : NaN
}

// fastOffset is how far a reading made at a speed is from 1×: against the nearest of the 1× controls (the first
// 1× and a fresh start at 1× later in the same run). The meter's own delay moves with the machine's load: on the
// 2-CPU rig a fresh 1× read +88 ms against the first one once the server was converting ahead, while the player
// was in step with both within 10 ms. A player really out at a speed is out against every control.
export function fastOffset(m, controls) {
  const ok = controls.filter((c) => Number.isFinite(c))
  if (!Number.isFinite(m) || !ok.length) return NaN
  return ok.map((c) => m - c).reduce((a, b) => (Math.abs(b) < Math.abs(a) ? b : a))
}

// liveSync reads a live watch's pairs ([{ at, d }], at in ms from when the channel started playing). The steady
// offset is the median from `steadyFromMs` on, when tune-in is long over; each pair after it is held to within
// `limit` ms of it. The tune-in offset is the median of the pairs in the first `tuneInMs`, against the steady
// one: the owner's bug, a picture standing still at tune-in while the sound started, shows as the sound coming
// early there (negative).
export function liveSync(pairs, { tuneInMs = 6000, steadyFromMs = 20000, limit = 80 } = {}) {
  const steady = pairs.filter((p) => p.at >= steadyFromMs)
  const early = pairs.filter((p) => p.at < tuneInMs)
  const base = median(steady.map((p) => p.d))
  const off = (p) => p.d - base
  const out = steady.filter((p) => Math.abs(off(p)) > limit)
  const tuneIn = early.length ? median(early.map(off)) : null
  return {
    pairs: pairs.length,
    steadyPairs: steady.length,
    steadyMedianMs: Number.isFinite(base) ? Math.round(base) : null,
    within: steady.length ? +((steady.length - out.length) / steady.length).toFixed(3) : null,
    worstMs: steady.length ? Math.round(Math.max(...steady.map((p) => Math.abs(off(p))))) : null,
    tuneInPairs: early.length,
    tuneInMs: tuneIn == null || !Number.isFinite(tuneIn) ? null : Math.round(tuneIn),
  }
}

// liveSyncFails says what's wrong with a liveSync summary over `seconds` of watching: too few pairs to tell
// (a flash every 2 s, so at least half of them must pair), fewer than `share` of them within the limit, or the
// tune-in more than the limit off.
export function liveSyncFails(s, seconds, { share = 0.95, limit = 80 } = {}) {
  const why = []
  const expected = Math.floor(seconds / 2)
  if (s.steadyPairs < expected / 2) why.push(`only ${s.steadyPairs} flashes paired with their beeps after tune-in (about ${expected} were shown)`)
  else if (s.within < share) why.push(`sound and picture within ${limit} ms on only ${Math.round(s.within * 100)}% of ${s.steadyPairs} flashes (worst ${s.worstMs} ms)`)
  if (s.tuneInMs != null && Math.abs(s.tuneInMs) > limit) why.push(`at tune-in the sound was ${Math.abs(s.tuneInMs)} ms ${s.tuneInMs < 0 ? 'ahead of' : 'behind'} the picture`)
  return why
}

// stills finds the picture standing still while the clock (the sound) moves on: samples [{ at, t, f, p }] (ms,
// the clock in s, frames shown, paused). A run of at least `ms` where the clock advanced by over a frame's worth
// and no new frame came is one: the owner's tune-in bug, which a clock-only freeze check doesn't see.
export function stills(samples, ms = 300) {
  const found = []
  let from = null
  const close = (end) => { if (from && end.at - from.at >= ms && end.t - from.t > 0.05) found.push({ at: from.at, ms: end.at - from.at }) }
  for (let i = 1; i < samples.length; i++) {
    const a = samples[i - 1], c = samples[i]
    const moving = !c.p && c.t > a.t
    const still = moving && c.f === a.f
    if (still && !from) from = a
    if (!still && from) { close(a); from = null }
  }
  if (from) close(samples.at(-1))
  return found
}
