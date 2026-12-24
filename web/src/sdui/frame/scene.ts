// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The scene witty-screens' Frame paints around a page (WittyModule crates/witty-screens, scene.rs), as its
// WebAssembly build hands it over in JSON. Only what the browser draws from is typed here.

export type Rect = { x: number; y: number; w: number; h: number }
// Colours are #rrggbbaa.
export type Paint =
  | { kind: 'box'; fill: string; line: string; thick: number; corner: number }
  | { kind: 'fade'; from: string; to: string; down: boolean; corner: number }
  | { kind: 'text'; text: string; style: { family: string; size: number; weight: number; line: number }; colour: string; lines: number; align: 'start' | 'centre' | 'end' }
  | { kind: 'picture'; url: string; fill: boolean; corner: number; before: string }
  | { kind: 'icon'; name: string; colour: string }
  | { kind: 'code'; value: string; route: boolean }
export type When = 'always' | 'focused' | 'hovered' | 'pressed'
export type Piece = { node: string; part?: string; rect: Rect; when?: When; paint: Paint; scroller?: number }
export type FrameAction = { type: string; to?: string; [k: string]: unknown }
export type Stop = { node: string; part?: string; rect: Rect; focus: { order: number; group: string }; action?: FrameAction; scroller?: number }
export type Access = { node: string; part?: string; rect: Rect; role: string; label?: string; parent?: number; selected?: boolean; expanded?: boolean; scroller?: number }
// A part of the menu longer than its room: `rect` is what is seen of it, `content` how long all of it is, along it or down it.
export type Scroller = { node: string; rect: Rect; content: number; down?: boolean; from_right?: boolean }
export type Scene = { height: number; pieces: Piece[]; stops: Stop[]; access: Access[]; scrollers?: Scroller[] }

// What a piece, a stop and a reader's entry of one node have in common.
export const keyOf = (x: { node: string; part?: string }) => x.node + '\u0000' + (x.part || '')

/** Things in their order, those of one scroller that stand together kept in one group: what is drawn and pressed inside it moves together. */
export function runs<T>(list: T[], of: (x: T) => number | undefined): { scroller?: number; items: T[] }[] {
  const out: { scroller?: number; items: T[] }[] = []
  for (const x of list) {
    const scroller = of(x), last = out[out.length - 1]
    if (last && last.scroller === scroller) last.items.push(x)
    else out.push({ ...(scroller === undefined ? {} : { scroller }), items: [x] })
  }
  return out
}
