// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The sound between the player and the speakers: the equaliser, the key change, and where karaoke comes in. Nothing
// here runs until something wants it: an element plays straight to the speakers until then. An element routed through
// Web Audio can't leave again, so the context has to be running before one is taken.
//
//   elements → deckOut → (hushed by a live karaoke set) → stemIn → [key] → preamp → bands → [limiter] → output → loudness
//
// The person's volume is the last thing before the speakers, so what only listens (the light show, the cover's pulse)
// hears a song played softly, or muted, as it is.
import pitchWorklet from './pitch-worklet.js?url&no-inline'
import { EQ_FREQS, isAppleMobile, type Sound } from './sound'

export type Graph = {
  ctx: AudioContext
  /** The finished sound before the volume, for something that only listens. */
  output: AudioNode
  /** What the player's own elements play, hushed or not. */
  deckOut: AudioNode
  /** Where karaoke's parts come in: before the key change and the equaliser, as a song does. */
  stemIn: AudioNode
  route: (el: HTMLMediaElement) => void
  /** Whether this element plays through here: then its volume is `loudness`, not its own. */
  has: (el: HTMLMediaElement) => boolean
  /** The person's volume, 0 to 1; 0 when muted. */
  loudness: (volume: number) => void
  set: (s: Sound) => void
  /** Silences the song's own sound while its parts are played in its place. */
  hush: (on: boolean) => void
  /** Half steps up or down, the speed unchanged. False where this browser can't. */
  setKey: (steps: number) => Promise<boolean>
  close: () => void
}

export async function openGraph(): Promise<Graph | null> {
  if (typeof AudioContext === 'undefined' || isAppleMobile()) return null
  const ctx = new AudioContext({ latencyHint: 'playback' })
  // Without a press the browser leaves it waiting: then nothing is routed, and nothing goes silent.
  await Promise.race([ctx.resume().catch(() => {}), new Promise((r) => window.setTimeout(r, 1000))])
  if (ctx.state !== 'running') { void ctx.close(); return null }
  const deckOut = ctx.createGain(), bus = ctx.createGain(), stemIn = ctx.createGain()
  const preamp = ctx.createGain(), output = ctx.createGain()
  deckOut.connect(bus).connect(stemIn).connect(preamp)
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
  const speaker = ctx.createGain()
  speaker.gain.value = 0
  output.connect(speaker).connect(ctx.destination)
  let limited = false
  let pitch: AudioWorkletNode | null = null
  let loading: Promise<void> | null = null
  const taken = new WeakSet<HTMLMediaElement>()
  const wake = () => { if (ctx.state === 'suspended') void ctx.resume().catch(() => {}) }
  ctx.addEventListener('statechange', wake)
  window.addEventListener('pointerdown', wake)
  window.addEventListener('keydown', wake)
  return {
    ctx, output, deckOut, stemIn,
    route: (el) => {
      if (taken.has(el)) return
      try { ctx.createMediaElementSource(el).connect(deckOut); taken.add(el) } catch { /* something else already listens through this element */ }
    },
    has: (el) => taken.has(el),
    loudness: (v) => { speaker.gain.setTargetAtTime(v, ctx.currentTime, 0.015) },
    set: (s) => {
      const at = ctx.currentTime
      filters.forEach((f, i) => f.gain.setTargetAtTime(s.eqOn ? s.eqGains[i] : 0, at, 0.02))
      preamp.gain.setTargetAtTime(s.eqOn ? 10 ** (s.preamp / 20) : 1, at, 0.02)
      const boosted = s.eqOn && (s.preamp > 0 || s.eqGains.some((g) => g > 0))
      if (boosted !== limited) { limited = boosted; last.disconnect(); last.connect(boosted ? limiter : output) }
    },
    hush: (on) => { bus.gain.setTargetAtTime(on ? 0 : 1, ctx.currentTime, 0.06) },
    setKey: async (steps) => {
      if (!steps && !pitch) return true
      if (typeof AudioWorkletNode === 'undefined' || !ctx.audioWorklet) return false
      try { await (loading ??= ctx.audioWorklet.addModule(pitchWorklet)) } catch { loading = null; return false }
      if (!pitch) {
        pitch = new AudioWorkletNode(ctx, 'wms-pitch', { outputChannelCount: [2] })
        stemIn.disconnect()
        stemIn.connect(pitch).connect(preamp)
      }
      pitch.parameters.get('ratio')?.setValueAtTime(2 ** (steps / 12), ctx.currentTime)
      return true
    },
    close: () => { window.removeEventListener('pointerdown', wake); window.removeEventListener('keydown', wake); void ctx.close().catch(() => {}) },
  }
}
