// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Karaoke's own corner of the sound graph. The singer goes through one chain of voice settings and the music through
// the other (fxChain.ts), then a limiter at -1 dB. Two ways in:
//   - the server's separated parts, each element routed to the chain of what it is;
//   - the quick version, made from the song as it plays: left minus right (the singer is nearly always in the middle)
//     with the bass, which is in the middle too, kept. The song keeps playing, unheard, as the clock.
import { FxChain } from './fxChain'
import type { Graph } from './graph'
import type { Fx } from './voiceFx'

const BASS_HZ = 120
const FADE_S = 0.25

export type Live = {
  /** How loud the singer and the music are, 0 to 1. */
  set: (voice: number, music: number) => void
  close: () => void
}

export type Stage = {
  stem: (el: HTMLMediaElement, singer: boolean) => void
  /** The way in for a part decoded whole: its own loudness, to the singer's chain or the music's. */
  part: (singer: boolean) => GainNode
  setFx: (fx: Fx) => void
  live: (onNarrow: (narrow: boolean) => void) => Live
  close: () => void
}

// An element can be taken only once, whatever stage it was.
const sources = new WeakMap<HTMLMediaElement, MediaElementAudioSourceNode>()

export function openStage(graph: Graph): Stage {
  const { ctx } = graph
  const out = ctx.createGain()
  const limiter = ctx.createDynamicsCompressor()
  limiter.threshold.value = -1; limiter.knee.value = 0; limiter.ratio.value = 20; limiter.attack.value = 0.002; limiter.release.value = 0.12
  out.connect(limiter).connect(graph.stemIn)
  out.gain.value = 0
  out.gain.setTargetAtTime(1, ctx.currentTime, FADE_S / 4)
  const fx = new FxChain(ctx, out)
  const held: AudioNode[] = []
  return {
    stem: (el, singer) => {
      let source = sources.get(el)
      if (!source) {
        try { source = ctx.createMediaElementSource(el) } catch { return }
        sources.set(el, source)
      }
      source.disconnect()
      source.connect(singer ? fx.voice : fx.music)
      held.push(source)
    },
    part: (singer) => {
      const gain = ctx.createGain()
      gain.gain.value = 0
      gain.connect(singer ? fx.voice : fx.music)
      held.push(gain)
      return gain
    },
    setFx: (to) => fx.set(to),
    live: (onNarrow) => {
      // Two channels whatever the song has: a mono song is the same on both sides.
      const stereo = ctx.createGain()
      stereo.channelCount = 2; stereo.channelCountMode = 'explicit'; stereo.channelInterpretation = 'speakers'
      graph.deckOut.connect(stereo)
      const split = ctx.createChannelSplitter(2)
      stereo.connect(split)
      const mono = () => { const n = ctx.createGain(); n.channelCount = 1; n.channelCountMode = 'explicit'; return n }
      const side = mono(), minus = mono(), mid = mono()
      minus.gain.value = -1
      mid.gain.value = 0.5
      split.connect(side, 0)
      split.connect(minus, 1)
      minus.connect(side)
      split.connect(mid, 0)
      split.connect(mid, 1)
      const high = ctx.createBiquadFilter(), low = ctx.createBiquadFilter()
      high.type = 'highpass'; high.frequency.value = BASS_HZ
      low.type = 'lowpass'; low.frequency.value = BASS_HZ
      side.connect(high)
      mid.connect(low)
      const full = ctx.createGain(), cut = ctx.createGain(), whole = ctx.createGain(), instrumental = ctx.createGain()
      stereo.connect(full).connect(fx.voice)
      high.connect(cut)
      low.connect(cut)
      cut.connect(instrumental)
      // A recording with nothing different between its sides: the whole song stands in, so there is never silence.
      whole.gain.value = 0
      stereo.connect(whole).connect(instrumental)
      instrumental.connect(fx.music)
      full.gain.value = 0
      const sideTap = ctx.createAnalyser(), midTap = ctx.createAnalyser()
      sideTap.fftSize = midTap.fftSize = 2048
      side.connect(sideTap)
      mid.connect(midTap)
      const buf = new Float32Array(2048)
      const power = (a: AnalyserNode) => { a.getFloatTimeDomainData(buf); let sum = 0; for (const v of buf) sum += v * v; return sum }
      let sides = 0, middle = 0, heard = 0, narrow = false
      const listen = window.setInterval(() => {
        const m = power(midTap)
        if (m < 0.001) return
        middle += m; sides += power(sideTap)
        if (++heard < 8) return
        const now = sides / middle < 0.001
        if (now !== narrow) {
          narrow = now
          whole.gain.setTargetAtTime(now ? 1 : 0, ctx.currentTime, 0.05)
          cut.gain.setTargetAtTime(now ? 0 : 1, ctx.currentTime, 0.05)
          onNarrow(now)
        }
        sides = middle = heard = 0
      }, 500)
      graph.hush(true)
      const nodes = [stereo, split, side, minus, mid, high, low, full, cut, whole, instrumental, sideTap, midTap]
      return {
        // A blend: the whole song crossed with the song without its middle.
        set: (voice, music) => {
          full.gain.setTargetAtTime(voice, ctx.currentTime, 0.03)
          instrumental.gain.setTargetAtTime((1 - voice) * music, ctx.currentTime, 0.03)
        },
        close: () => {
          window.clearInterval(listen)
          graph.hush(false)
          try { graph.deckOut.disconnect(stereo) } catch { /* already */ }
          nodes.forEach((n) => n.disconnect())
        },
      }
    },
    close: () => {
      held.forEach((n) => n.disconnect())
      fx.close()
      out.disconnect()
      limiter.disconnect()
    },
  }
}
