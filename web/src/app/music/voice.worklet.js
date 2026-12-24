// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Takes the singer out of a song as it plays: crates/witty-voice-wasm, driven a block at a time by VoiceCore. The one
// implementation for both places it can run: the audio thread (the processor at the end) and, where a page has no
// AudioWorklet (plain http://), the page's own thread (voice.ts). Both give two stereo signals, the same number of
// frames late, so that they can be mixed without combing: the song without its singer, and the song as it came in.
// Plain JavaScript with no imports, as the audio thread loads this file as it is.

/** The most frames one block holds, and where channel two starts in the wasm's buffers (CAPACITY in the crate). */
const CAPACITY = 4096
/** A block quieter than this (mean square) says nothing about whether the song is mono. */
const QUIET = 1e-6

export class VoiceCore {
  /** `wasm` is the exports of an instance of its own. Nothing is allocated after this. */
  constructor(wasm, rate, strong) {
    const h = wasm.voice_create(rate, strong ? 1 : 0)
    // The views only now: voice_create may have moved the memory.
    const buffer = wasm.memory.buffer
    const input = wasm.voice_input(h), output = wasm.voice_output(h)
    this.inLeft = new Float32Array(buffer, input, CAPACITY)
    this.inRight = new Float32Array(buffer, input + CAPACITY * 4, CAPACITY)
    this.outLeft = new Float32Array(buffer, output, CAPACITY)
    this.outRight = new Float32Array(buffer, output + CAPACITY * 4, CAPACITY)
    this.wasm = wasm
    this.h = h
    this.rate = rate
    /** How many frames late both signals are. */
    this.late = wasm.voice_latency(h)
    this.dryLeft = new Float32Array(this.late)
    this.dryRight = new Float32Array(this.late)
    this.at = 0
    // Sound enough to judge by since the start or the last seek: one second of it.
    this.heard = 0
    this.mono = false
  }

  /** `{ amount: 0..1 }`, or `{ reset: true }` for a seek. */
  told(m) {
    if (m.amount !== undefined) this.wasm.voice_set_amount(this.h, m.amount)
    else if (m.reset) {
      this.wasm.voice_reset(this.h)
      this.dryLeft.fill(0)
      this.dryRight.fill(0)
      this.heard = 0
    }
  }

  /**
   * One block of up to CAPACITY frames. No input (null) is silence, so what is still held comes out. Answers whether
   * the song is mono when that has just changed, and otherwise null.
   */
  run(left, right, withoutLeft, withoutRight, wholeLeft, wholeRight) {
    const n = withoutLeft.length
    const { inLeft, inRight, outLeft, outRight, dryLeft, dryRight } = this
    let energy = 0
    for (let i = 0; i < n; i++) {
      const l = left ? left[i] : 0, r = right ? right[i] : 0
      inLeft[i] = l
      inRight[i] = r
      energy += l * l + r * r
    }
    this.wasm.voice_push(this.h, n)
    let at = this.at
    for (let i = 0; i < n; i++) {
      withoutLeft[i] = outLeft[i]
      withoutRight[i] = outRight[i]
      wholeLeft[i] = dryLeft[at]
      wholeRight[i] = dryRight[at]
      dryLeft[at] = inLeft[i]
      dryRight[at] = inRight[i]
      if (++at === dryLeft.length) at = 0
    }
    this.at = at
    if (energy > QUIET * n) this.heard += n
    if (this.heard < this.rate) return null
    const mono = this.wasm.voice_is_mono(this.h) === 1
    if (mono === this.mono) return null
    this.mono = mono
    return mono
  }

  free() {
    this.wasm.voice_free(this.h)
  }
}

// On the audio thread only.
if (typeof registerProcessor === 'function') {
  class WmsVoice extends AudioWorkletProcessor {
    constructor(options) {
      super()
      this.core = null
      this.port.onmessage = (e) => this.told(e.data)
      try {
        const { module, strong } = options.processorOptions
        this.core = new VoiceCore(new WebAssembly.Instance(module, {}).exports, sampleRate, strong)
        this.port.postMessage({ ready: this.core.late })
      } catch (e) {
        this.port.postMessage({ failed: String(e) })
      }
    }

    told(m) {
      if (!this.core) return
      if (m.free) {
        this.core.free()
        this.core = null
      } else this.core.told(m)
    }

    process(inputs, outputs) {
      if (!this.core) return false
      const input = inputs[0], without = outputs[0], whole = outputs[1]
      // Nothing connected or nothing playing has no channels.
      const mono = this.core.run(input[0], input[1] || input[0], without[0], without[1], whole[0], whole[1])
      if (mono !== null) this.port.postMessage({ mono })
      return true
    }
  }

  registerProcessor('wms-voice', WmsVoice)
}
