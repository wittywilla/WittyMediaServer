// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// voice.worklet.js (the processor, and the VoiceCore both threads run) with the real wasm, on made-up sound: numbers only, nothing is played.
import assert from 'node:assert/strict'
import { existsSync, readFileSync } from 'node:fs'
import { test } from 'node:test'

const wasm = new URL('../../../.cache/wittyvoice/witty_voice.wasm', import.meta.url)
const skip = !existsSync(wasm) && 'voice removal is not built: run `node scripts/voice-wasm.mjs` from the repository root'

// What the audio thread gives a processor.
let Voice
globalThis.AudioWorkletProcessor = class {
  constructor() { this.said = []; this.port = { postMessage: (m) => this.said.push(m), onmessage: null } }
}
globalThis.registerProcessor = (_, made) => { Voice = made }
const { VoiceCore } = await import('./voice.worklet.js')

const BLOCK = 128
const tone = (hz, rate, n, level) => level * Math.sin((2 * Math.PI * hz * n) / rate)

/** A singer in the middle (vibrato, pauses), a different tone on each side, and a bass in the middle. */
function song(rate, seconds) {
  const length = Math.floor((rate * seconds) / BLOCK) * BLOCK
  const left = new Float32Array(length), right = new Float32Array(length)
  let phase = 0
  for (let n = 0; n < length; n++) {
    const t = n / rate
    phase += (2 * Math.PI * 440 * 2 ** ((25 / 1200) * Math.sin(2 * Math.PI * 5.5 * t))) / rate
    // 1.6 s of singing, 0.4 s of rest, eased over 20 ms.
    const at = t % 2
    const sings = Math.max(0, Math.min(1, at / 0.02, (1.6 - at) / 0.02))
    const middle = 0.25 * sings * Math.sin(phase) + tone(60, rate, n, 0.2)
    left[n] = middle + tone(1900, rate, n, 0.15)
    right[n] = middle + tone(3100, rate, n, 0.15)
  }
  return [left, right]
}

async function make(rate, strong = false) {
  globalThis.sampleRate = rate
  const module = await WebAssembly.compile(readFileSync(wasm))
  const it = new Voice({ processorOptions: { module, strong } })
  assert.ok(it.said[0].ready, it.said[0].failed)
  return it
}

/** Plays `input` through in blocks, as the audio thread does: [without left, right, whole left, right]. */
function play(it, [left, right]) {
  const out = Array.from({ length: 4 }, () => new Float32Array(left.length))
  for (let at = 0; at < left.length; at += BLOCK) {
    const to = (a) => a.subarray(at, at + BLOCK)
    it.process([[to(left), to(right)]], [[to(out[0]), to(out[1])], [to(out[2]), to(out[3])]])
  }
  return out
}

function fft(re, im) {
  const n = re.length
  for (let i = 1, j = 0; i < n; i++) {
    let bit = n >> 1
    for (; j & bit; bit >>= 1) j ^= bit
    j ^= bit
    if (i < j) { [re[i], re[j]] = [re[j], re[i]]; [im[i], im[j]] = [im[j], im[i]] }
  }
  for (let size = 2; size <= n; size *= 2) {
    const step = (-2 * Math.PI) / size
    for (let k = 0; k < size / 2; k++) {
      const c = Math.cos(step * k), s = Math.sin(step * k)
      for (let a = k; a < n; a += size) {
        const b = a + size / 2
        const x = re[b] * c - im[b] * s, y = re[b] * s + im[b] * c
        re[b] = re[a] - x; im[b] = im[a] - y; re[a] += x; im[a] += y
      }
    }
  }
}

/** The power between two frequencies, in dB, of 2^17 samples from `from`. */
function band(samples, rate, from, low, high) {
  const n = 1 << 17
  const re = new Float64Array(n), im = new Float64Array(n)
  for (let i = 0; i < n; i++) re[i] = samples[from + i] * (0.5 - 0.5 * Math.cos((2 * Math.PI * i) / n))
  fft(re, im)
  let sum = 0
  for (let k = Math.ceil((low * n) / rate); k <= (high * n) / rate; k++) sum += re[k] ** 2 + im[k] ** 2
  return 10 * Math.log10(sum + 1e-30)
}

for (const rate of [44100, 48000]) {
  test(`${rate} Hz: the singer goes, the sides and bass stay, the whole song is the input, late`, { skip }, async (t) => {
    const input = song(rate, 8)
    const it = await make(rate)
    const late = it.said[0].ready
    assert.equal(late, 12288)
    const started = performance.now()
    const [without, , whole, wholeRight] = play(it, input)
    const cpu = (performance.now() - started) / (input[0].length / rate)

    // Output 1 is the input, exactly the declared latency late.
    for (let n = 0; n < input[0].length; n++) {
      const l = n < late ? 0 : input[0][n - late], r = n < late ? 0 : input[1][n - late]
      if (whole[n] !== l || wholeRight[n] !== r) assert.fail(`dry differs at ${n}`)
    }
    const from = rate
    const moved = (low, high) => band(without, rate, from + late, low, high) - band(input[0], rate, from, low, high)
    const singer = moved(400, 485), side = moved(1880, 1920), bass = moved(50, 70)
    t.diagnostic(`singer ${singer.toFixed(1)} dB, side ${side.toFixed(2)} dB, bass ${bass.toFixed(2)} dB, ${cpu.toFixed(1)} ms of processor a second`)
    assert.ok(singer <= -15, `singer ${singer}`)
    assert.ok(Math.abs(side) <= 2, `side ${side}`)
    assert.ok(Math.abs(bass) <= 3, `bass ${bass}`)

    // No dropouts: every 10 ms of what is left holds the sides and the bass.
    const size = Math.round(rate / 100)
    for (let at = late + 4096; at + size <= without.length; at += size) {
      let sum = 0
      for (let n = at; n < at + size; n++) sum += without[n] ** 2
      assert.ok(Math.sqrt(sum / size) > 0.1, `a gap at ${(at / rate).toFixed(2)} s`)
    }
  })
}

test('nothing taken gives the input, both ways; a reset leaves no tail', { skip }, async () => {
  const input = song(44100, 3)
  const it = await make(44100, true)
  it.told({ amount: 0 })
  const [without, , whole] = play(it, input)
  for (let n = 2 * 12288; n < without.length; n++) assert.ok(Math.abs(without[n] - whole[n]) < 1e-4, `at ${n}`)
  it.told({ amount: 1 })
  play(it, input)
  it.told({ reset: true })
  const quiet = new Float32Array(BLOCK * 200)
  for (const out of play(it, [quiet, quiet])) assert.ok(out.every((v) => Math.abs(v) < 1e-9))
})

test('a mono song is told of after a second of it, and a stereo one is not', { skip }, async () => {
  const [left, right] = song(44100, 3)
  const mono = await make(44100)
  play(mono, [left, left])
  assert.deepEqual(mono.said.slice(1), [{ mono: true }])
  const stereo = await make(44100)
  play(stereo, [left, right])
  assert.deepEqual(stereo.said.slice(1), [])
})

test('the page thread\'s blocks of 4096 give what the audio thread\'s of 128 give', { skip }, async () => {
  const [left, right] = song(44100, 3)
  const length = Math.floor(left.length / 4096) * 4096
  const small = play(await make(44100), [left.subarray(0, length), right.subarray(0, length)])
  const core = new VoiceCore((await WebAssembly.instantiate(readFileSync(wasm), {})).instance.exports, 44100, false)
  const large = Array.from({ length: 4 }, () => new Float32Array(length))
  for (let at = 0; at < length; at += 4096) {
    const to = (a) => a.subarray(at, at + 4096)
    core.run(to(left), to(right), ...large.map(to))
  }
  assert.deepEqual(large, small)
})

test('a processor lets its remover go', { skip }, async () => {
  const it = await make(44100)
  it.told({ free: true })
  assert.equal(it.process([[]], [[new Float32Array(BLOCK), new Float32Array(BLOCK)], [new Float32Array(BLOCK), new Float32Array(BLOCK)]]), false)
})
