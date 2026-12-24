// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the app uses of the visualizer's web part, for type checking a tree where scripts/visualizer.mjs hasn't run.
// Where it has, its own declarations are used instead (tsconfig.json, `paths`).

export type Saved = { module: Record<string, unknown>; player: { notice: boolean; on: boolean; favourites: string[]; ownEffect: string | null } }
export type Mounted = {
  /** The element that was added; its controls are in its own open shadow tree. */
  element: HTMLElement
  /** off, notice, checking, noGuard, hidden, still or drawing. */
  phase: () => string
  setPlayback: (state: 'playing' | 'paused' | 'stopped') => void
  turnOn: () => void
  /** A game controller's button; false when it isn't the visualizer's. */
  pad: (button: number) => boolean
  unmount: () => void
}
export function mount(parent: HTMLElement, options: Record<string, unknown>): Promise<Mounted>
export function deviceStore(person: string): { all: () => Promise<string[]>; put: (id: string, text: string) => Promise<void>; remove: (id: string) => Promise<void> }
