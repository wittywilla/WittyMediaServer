// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the Connect page uses of WittyRelay's browser half, for type checking where it isn't built
// (scripts/relay-wasm.mjs writes the real one, src/connect/pkg).
export default function init(): Promise<unknown>
export class Answer {
  readonly status: number
  readonly headers: string[]
  next(): Promise<Uint8Array<ArrayBuffer> | undefined>
  stop(): Promise<void>
}
export class Way {
  constructor(seed?: Uint8Array | null)
  connect(server: string, addrs: string[]): Promise<string>
  meet(server: string, addrs: string[]): Promise<void>
  whereabouts(server: string): Promise<string[]>
  way(server: string): string | undefined
  leave(server: string): void
  ask(server: string, method: string, path: string, headers: string[], body?: Uint8Array | null): Promise<Answer>
}
export function enrol(server: string, addrs: string[], secret: string, name: string, seed: Uint8Array): Promise<string>
export function read_link(text: string): string
export function read_file(bytes: Uint8Array, password?: string | null): string
