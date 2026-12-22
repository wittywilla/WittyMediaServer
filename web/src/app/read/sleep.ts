// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The sleep timer, kept outside the page so it still pauses after the person has gone elsewhere in the app.

export type Sleep = { kind: string }

let state: Sleep = { kind: 'off' }
let timer = 0
const listeners = new Set<() => void>()

const set = (next: Sleep) => { state = next; for (const f of [...listeners]) f() }

export const sleepState = () => state
export function onSleep(f: () => void) {
  listeners.add(f)
  return () => { listeners.delete(f) }
}

/** `kind` is what was chosen ('off', minutes, or 'chapter'); `seconds` is how long until the player pauses. */
export function setSleep(kind: string, seconds: number) {
  window.clearTimeout(timer)
  set({ kind })
  if (kind === 'off' || !(seconds > 0)) return
  timer = window.setTimeout(() => {
    document.querySelector<HTMLMediaElement>('.player-host video')?.pause()
    set({ kind: 'off' })
  }, seconds * 1000)
}
