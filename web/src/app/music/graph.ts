// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The equaliser between the player and the speakers. Nothing here runs until it is turned on: an element plays straight
// to the speakers until then. An element routed through Web Audio can't leave again, so the context has to be running
// before one is taken.
import { EQ_FREQS, isAppleMobile, type Sound } from './sound'

export type Graph = {
  ctx: AudioContext
  /** What goes to the speakers, for something that only listens. */
  output: AudioNode
  route: (el: HTMLMediaElement) => void
  set: (s: Sound) => void
  close: () => void
}

export async function openGraph(): Promise<Graph | null> {
  if (typeof AudioContext === 'undefined' || isAppleMobile()) return null
  const ctx = new AudioContext({ latencyHint: 'playback' })
  // Without a press the browser leaves it waiting: then nothing is routed, and nothing goes silent.
  await Promise.race([ctx.resume().catch(() => {}), new Promise((r) => window.setTimeout(r, 1000))])
  if (ctx.state !== 'running') { void ctx.close(); return null }
  const preamp = ctx.createGain(), output = ctx.createGain()
  const filters = EQ_FREQS.map((f, i) => {
    const b = ctx.createBiquadFilter()
    b.type = i === 0 ? 'lowshelf' : i === EQ_FREQS.length - 1 ? 'highshelf' : 'peaking'
    b.frequency.value = f
    b.Q.value = 1.1
    return b
  })
  filters.reduce((a, b) => { a.connect(b); return b })
  // A limiter at -1 dB, in the way only while something is boosted.
  const limiter = ctx.createDynamicsCompressor()
  limiter.threshold.value = -1; limiter.knee.value = 0; limiter.ratio.value = 20; limiter.attack.value = 0.003; limiter.release.value = 0.1
  limiter.connect(output)
  preamp.connect(filters[0])
  const last = filters[filters.length - 1]
  last.connect(output)
  output.connect(ctx.destination)
  let limited = false
  const taken = new WeakSet<HTMLMediaElement>()
  const wake = () => { if (ctx.state === 'suspended') void ctx.resume().catch(() => {}) }
  ctx.addEventListener('statechange', wake)
  window.addEventListener('pointerdown', wake)
  window.addEventListener('keydown', wake)
  return {
    ctx, output,
    route: (el) => {
      if (taken.has(el)) return
      try { ctx.createMediaElementSource(el).connect(preamp); taken.add(el) } catch { /* something else already listens through this element */ }
    },
    set: (s) => {
      const at = ctx.currentTime
      filters.forEach((f, i) => f.gain.setTargetAtTime(s.eqOn ? s.eqGains[i] : 0, at, 0.02))
      preamp.gain.setTargetAtTime(s.eqOn ? 10 ** (s.preamp / 20) : 1, at, 0.02)
      const boosted = s.eqOn && (s.preamp > 0 || s.eqGains.some((g) => g > 0))
      if (boosted !== limited) { limited = boosted; last.disconnect(); last.connect(boosted ? limiter : output) }
    },
    close: () => { window.removeEventListener('pointerdown', wake); window.removeEventListener('keydown', wake); void ctx.close().catch(() => {}) },
  }
}
