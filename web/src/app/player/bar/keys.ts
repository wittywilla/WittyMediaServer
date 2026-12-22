// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The video player's keys, as the guide's table lists them (Keyboard shortcuts): which key does what, as a plain rule.
// Space, K and Esc stay with the player itself; the timeline has its own keys while it holds the focus.

export type BarKey =
  | { do: 'seek'; by: number } | { do: 'volume'; by: number } | { do: 'mute' } | { do: 'speed'; step: 1 | -1 }
  | { do: 'fullscreen' } | { do: 'remote' } | { do: 'info' } | { do: 'quality' } | { do: 'help' }

/**
 * What a key asks of the player; null for a key that isn't one of the bar's. `onPicture`: the focus is on the picture,
 * not on a control, where the arrows move between the controls (tv.ts) and must be left alone.
 */
export function barKey(e: { key: string; ctrlKey?: boolean; metaKey?: boolean; altKey?: boolean }, onPicture: boolean): BarKey | null {
  if (e.ctrlKey || e.metaKey || e.altKey) return null
  switch (e.key) {
    case 'ArrowLeft': return onPicture ? { do: 'seek', by: -10 } : null
    case 'ArrowRight': return onPicture ? { do: 'seek', by: 10 } : null
    case 'ArrowUp': return onPicture ? { do: 'volume', by: 0.05 } : null
    case 'ArrowDown': return onPicture ? { do: 'volume', by: -0.05 } : null
    case 'm': case 'M': return { do: 'mute' }
    case '<': return { do: 'speed', step: -1 }
    case '>': return { do: 'speed', step: 1 }
    case 'f': case 'F': return { do: 'fullscreen' }
    case 'r': case 'R': return { do: 'remote' }
    case 'i': case 'I': return { do: 'info' }
    case 'q': case 'Q': return { do: 'quality' }
    case '?': return { do: 'help' }
    default: return null
  }
}

/** The speed one step slower or faster in the list; the same one at either end. */
export function stepSpeed(speeds: number[], now: number, step: 1 | -1): number {
  const i = speeds.indexOf(now)
  return speeds[Math.max(0, Math.min(speeds.length - 1, (i < 0 ? speeds.indexOf(1) : i) + step))] ?? now
}
