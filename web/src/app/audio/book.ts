// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The audiobook being heard, its speed and its sleep timer. Kept outside the book's page, so all three go on after the
// person has gone elsewhere in the app. AudioKeeper acts on them.

import { keepSpeed, speedKept } from '../music/prefs'
import { playerMedia } from './handle'
import type { Span } from './model'

export type Book = {
  /** The book's files, in order. */
  files: string[]
  /** The chapters inside the file, for a book that is one file. */
  chapters: Span[]
  /** The fastest the server lets anyone play. */
  maxSpeed: number
}

/** `kind` is what was chosen: 'off', a number of minutes, or 'chapter'. */
export type Sleep = { kind: string; until?: number }

type State = { speed: number; sleep: Sleep }

let book: Book | null = null
let state: State = { speed: speedKept('audiobook'), sleep: { kind: 'off' } }
const listeners = new Set<() => void>()
const set = (change: Partial<State>) => { state = { ...state, ...change }; for (const f of [...listeners]) f() }

export const listening = () => state
export function onListening(f: () => void) {
  listeners.add(f)
  return () => { listeners.delete(f) }
}

export const theBook = () => book
export const setBook = (b: Book) => { book = b }
export const inBook = (item: string) => !!book?.files.includes(item)
/** Nobody's book any more: another account, or signed out. */
export function forgetBook() {
  book = null
  set({ sleep: { kind: 'off' } })
}

export const speedNow = () => Math.min(state.speed, book?.maxSpeed ?? 1)
export function setSpeed(x: number) {
  if (x === state.speed) return
  keepSpeed('audiobook', x)
  set({ speed: x })
}
/** The choice, applied to what is playing now. */
export function chooseSpeed(x: number) {
  setSpeed(x)
  const m = playerMedia()
  if (m) m.defaultPlaybackRate = m.playbackRate = speedNow()
}

export const setSleep = (kind: string) =>
  set({ sleep: kind === 'off' || kind === 'chapter' ? { kind } : { kind, until: Date.now() + Number(kind) * 60_000 } })
