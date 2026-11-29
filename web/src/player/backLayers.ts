// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Back (a phone's gesture, the browser's button) closes what is open over the picture first (a menu, the Options
// sheet, the quality list, a track picker) and only then leaves the player. Everything open over one player shares
// one entry in the history: the Options sheet hands over to the quality list in a single step, and two entries, one
// taken out as the other goes in, would race. Built on ui/backEntry.ts, which says how the entry is kept.

type Layer = { close: () => void }
// What ui/backEntry.ts's openBackEntry does, already given its history and its mark: takes what to do when Back
// removes the entry, and returns how to take the entry out when everything closed another way.
export type OpenEntry = (gone: () => void) => () => void

export function backLayers(openEntry: OpenEntry, later: (f: () => void) => void = (f) => { setTimeout(f, 0) }) {
  const open: Layer[] = []
  let remove: (() => void) | null = null
  const settle = () => {
    if (open.length && !remove) {
      remove = openEntry(() => {
        // Back: the entry has gone. The one on top closes; if others are still open, they get an entry again.
        remove = null
        open.pop()?.close()
        settle()
      })
    } else if (!open.length && remove) { const r = remove; remove = null; r() }
  }
  return {
    // add: something opened. The function it returns is for when it closes any other way (its ×, Esc, a tap outside).
    add(close: () => void) {
      const layer = { close }
      open.push(layer)
      settle()
      return () => {
        const i = open.indexOf(layer)
        if (i < 0) return
        open.splice(i, 1)
        // Not at once: what closes may be handing over to something that opens in the same step.
        later(settle)
      }
    },
    size: () => open.length,
  }
}
