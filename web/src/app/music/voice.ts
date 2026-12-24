// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Loads voice removal for the browser (voice.worklet.js and the wasm scripts/voice-wasm.mjs builds) the first time
// karaoke asks for it, both as files of the app's own. It runs on the audio thread where there is an AudioWorklet, and
// otherwise (a page over plain http://, as most home servers are) on the page's own thread by a ScriptProcessorNode:
// deprecated, but every browser still has it there.
import { VoiceCore } from './voice.worklet.js'
import workletUrl from './voice.worklet.js?url&no-inline'

// Looked up this way so that a dev server without the built file still starts (the app build refuses it: pinned()).
const found = import.meta.glob<string>('../../../.cache/wittyvoice/witty_voice.wasm', { eager: true, query: '?url&no-inline', import: 'default' })
const wasmUrl = Object.values(found)[0]

/** How long each step of loading may take before the next way is tried. */
const PATIENCE_MS = 5000
/** Frames in a block on the page's own thread: about 90 ms, so that drawing the page doesn't starve it. */
const BLOCK = 4096

export type VoiceNode = {
  /** What the song is connected to. */
  input: AudioNode
  /** Two stereo signals, both `latency` late: the song without its singer, and the song as it came. */
  connect: (without: AudioNode, whole: AudioNode) => void
  /** In seconds. */
  latency: number
  /** How much of the singer the first signal has had taken out, 0 to 1; a change is smooth. */
  amount: (to: number) => void
  /** Forgets the sound so far, as for a seek. */
  reset: () => void
  free: () => void
}

type Options = { strong: boolean; onMono: (mono: boolean) => void; onBroken: () => void }

let compiled: Promise<WebAssembly.Module> | null = null
const added = new WeakMap<BaseAudioContext, Promise<void>>()

async function compile(url: string): Promise<WebAssembly.Module> {
  const get = async () => { const r = await fetch(url); if (!r.ok) throw new Error(`${url}: ${r.status}`); return r }
  // Streaming needs the right content type; the plain way does without.
  try { return await WebAssembly.compileStreaming(get()) } catch { return WebAssembly.compile(await (await get()).arrayBuffer()) }
}

function within<T>(what: Promise<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('voice removal took too long to load')), PATIENCE_MS)
    what.then(resolve, reject).finally(() => clearTimeout(timer))
  })
}

async function onAudioThread(ctx: BaseAudioContext, module: WebAssembly.Module, { strong, onMono, onBroken }: Options): Promise<VoiceNode> {
  let loaded = added.get(ctx)
  if (!loaded) {
    loaded = ctx.audioWorklet.addModule(workletUrl).catch((e) => { added.delete(ctx); throw e })
    added.set(ctx, loaded)
  }
  await within(loaded)
  const node = new AudioWorkletNode(ctx, 'wms-voice', {
    numberOfInputs: 1, numberOfOutputs: 2, outputChannelCount: [2, 2],
    // A mono song is the same on both sides.
    channelCount: 2, channelCountMode: 'explicit', channelInterpretation: 'speakers',
    processorOptions: { module, strong },
  })
  const free = () => { node.port.postMessage({ free: true }); node.port.onmessage = null; node.onprocessorerror = null; node.disconnect() }
  const ready = new Promise<number>((resolve, reject) => {
    node.onprocessorerror = () => reject(new Error('voice removal stopped'))
    node.port.onmessage = (e: MessageEvent<{ ready?: number; failed?: string; mono?: boolean }>) => {
      const m = e.data
      if (m.failed !== undefined) reject(new Error(m.failed))
      else if (m.mono !== undefined) onMono(m.mono)
      else if (m.ready !== undefined) { node.onprocessorerror = onBroken; resolve(m.ready) }
    }
  })
  const late = await within(ready).catch((e) => { free(); throw e })
  return {
    input: node,
    connect: (without, whole) => { node.connect(without, 0); node.connect(whole, 1) },
    latency: late / ctx.sampleRate,
    amount: (to) => node.port.postMessage({ amount: to }),
    reset: () => node.port.postMessage({ reset: true }),
    free,
  }
}

async function onPageThread(ctx: BaseAudioContext, module: WebAssembly.Module, { strong, onMono, onBroken }: Options): Promise<VoiceNode> {
  const core = new VoiceCore((await within(WebAssembly.instantiate(module, {}))).exports, ctx.sampleRate, strong)
  // Four channels out: two of each signal.
  const node = ctx.createScriptProcessor(BLOCK, 2, 4)
  const gate = ctx.createGain(), split = ctx.createChannelSplitter(4)
  const first = ctx.createChannelMerger(2), second = ctx.createChannelMerger(2)
  node.connect(gate).connect(split)
  split.connect(first, 0, 0)
  split.connect(first, 1, 1)
  split.connect(second, 2, 0)
  split.connect(second, 3, 1)
  // The block that waits to be taken in when a seek comes was heard before it.
  let stale = false
  let done = false
  const free = () => {
    if (done) return
    done = true
    node.onaudioprocess = null
    for (const n of [node, gate, split, first, second]) n.disconnect()
    core.free()
  }
  node.onaudioprocess = ({ inputBuffer: i, outputBuffer: o }) => {
    try {
      const mono = core.run(stale ? null : i.getChannelData(0), stale ? null : i.getChannelData(1),
        o.getChannelData(0), o.getChannelData(1), o.getChannelData(2), o.getChannelData(3))
      stale = false
      if (mono !== null) onMono(mono)
    } catch {
      free()
      onBroken()
    }
  }
  return {
    input: node,
    connect: (without, whole) => { first.connect(without); second.connect(whole) },
    // The browser holds one block while it fills and one while it plays, on top of the remover's own.
    latency: (core.late + 2 * BLOCK) / ctx.sampleRate,
    amount: (to) => { if (!done) core.told({ amount: to }) },
    reset: () => {
      if (done) return
      core.told({ reset: true })
      stale = true
      // What the browser already holds, made before the seek, isn't heard.
      gate.gain.cancelScheduledValues(ctx.currentTime)
      gate.gain.setValueAtTime(0, ctx.currentTime)
      gate.gain.setValueAtTime(1, ctx.currentTime + (2 * BLOCK) / ctx.sampleRate)
    },
    free,
  }
}

/** Rejects where neither way can be had, or the files don't load. */
export async function voiceNode(ctx: BaseAudioContext, options: Options): Promise<VoiceNode> {
  if (!wasmUrl || typeof WebAssembly === 'undefined') throw new Error('no voice removal here')
  compiled ??= compile(wasmUrl).catch((e) => { compiled = null; throw e })
  const module = await within(compiled)
  if (ctx.audioWorklet && typeof AudioWorkletNode !== 'undefined') {
    try { return await onAudioThread(ctx, module, options) } catch { /* the page's thread, then */ }
  }
  return onPageThread(ctx, module, options)
}
