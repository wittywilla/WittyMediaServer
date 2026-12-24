// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A live stream's window: the stretch that can be seen, on the element's own clock, from the oldest the server still
// holds to the live point. Pure.

export type LiveWindow = { start: number; edge: number; slack: number }

/** hls.js's list of pieces, as far as the window needs it. */
export type ListDetails = { live?: boolean; edge: number; targetduration: number; fragments: { start: number }[] }

/** How far behind the newest piece the live point is where the browser plays the list itself. */
export const NATIVE_HOLD_S = 6

/** The window of an hls.js list. `sync` is where hls.js itself would play it live, when it says. */
export function listWindow(d: ListDetails, sync: number | null | undefined): LiveWindow | null {
  const start = d.fragments[0]?.start
  if (start === undefined || !(d.edge > start)) return null
  const hold = 3 * (d.targetduration || 2)
  const edge = Math.max(start, Math.min(d.edge, sync ?? d.edge - hold))
  return { start, edge, slack: Math.max(6, 2 * (d.targetduration || 2)) }
}

/** The window of what the element says it can go to (the browser's own HLS). */
export function seekableWindow(ranges: { length: number; start: (i: number) => number; end: (i: number) => number }): LiveWindow | null {
  if (!ranges.length) return null
  const start = ranges.start(0), end = ranges.end(ranges.length - 1)
  if (!Number.isFinite(end) || !(end > start)) return null
  return { start, edge: Math.max(start, end - NATIVE_HOLD_S), slack: 2 * NATIVE_HOLD_S }
}

/** Whether what is on the screen counts as live: playing, and no further back than the slack. */
export const atLiveEdge = (w: LiveWindow, at: number, paused: boolean) => !paused && at >= w.edge - w.slack
