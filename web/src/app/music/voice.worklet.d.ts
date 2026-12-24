// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What of voice.worklet.js the page's own thread uses.

export class VoiceCore {
  constructor(wasm: WebAssembly.Exports, rate: number, strong: boolean)
  readonly late: number
  told(m: { amount?: number; reset?: boolean }): void
  run(left: Float32Array | null, right: Float32Array | null, withoutLeft: Float32Array, withoutRight: Float32Array, wholeLeft: Float32Array, wholeRight: Float32Array): boolean | null
  free(): void
}
