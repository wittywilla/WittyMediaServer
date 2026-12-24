// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What a press on the picture does, one rule for every player (films, live TV, a video inside a page). It goes by
// the kind of pointer that made the press, never by the size of the screen: a laptop with a touch screen and a mouse
// gets both right.

// A finger or a pen. A mouse (and a keyboard's or a remote's "click", which has no pointer type) is the other kind.
export const isFinger = (pointerType: string | undefined | null) => pointerType === 'touch' || pointerType === 'pen'

export type Tap = {
  pointerType: string | undefined | null
  // The controls had faded when the press began (before the press itself brought them back).
  hidden: boolean
  paused: boolean
  // The press landed where the control bar sits, along the bottom.
  onBar?: boolean
  // A menu, sheet or panel is open over the picture.
  menuOpen?: boolean
}
export type TapAction = 'show' | 'hide' | 'toggle-play' | 'none'

// A finger's tap shows the controls, or hides them if they're up, as on any phone's player: pausing is the play
// button's job. The controls stay while the picture is paused (a still picture always says it's paused) and while a
// menu is open. A mouse click plays and pauses; a click where the bar sits, while it has faded, is someone reaching
// for the seek bar a moment too late, so it brings the bar back instead (#634).
export function pictureTap(tap: Tap): TapAction {
  if (isFinger(tap.pointerType)) {
    if (tap.hidden) return 'show'
    return tap.paused || tap.menuOpen ? 'none' : 'hide'
  }
  if (tap.hidden && tap.onBar) return 'show'
  return 'toggle-play'
}

// A double tap on the left or right third of the picture skips back or on, as phones' video players have it. While the
// mark of a skip is still up, one tap is enough: on the same side it adds another step, on the other side it turns
// round and counts anew. A step is what the button on that side does: 10 seconds back, 30 on. The middle third has no double tap: two taps there are two taps.
export const DOUBLE_TAP_MS = 300
export const MORE_TAPS_MS = 650
export const BACK_SECONDS = 10
export const FORWARD_SECONDS = 30
export type Side = 'left' | 'middle' | 'right'
export const sideOf = (fraction: number): Side => (fraction < 1 / 3 ? 'left' : fraction > 2 / 3 ? 'right' : 'middle')
// What is remembered between taps: when and where the last one was, and how many the run has had.
export type TapRun = { at: number; side: Side; count: number }
export type RunStep = {
  run: TapRun
  // 0: a single tap (do what pictureTap says). -1 or 1: skip back or on.
  skip: -1 | 0 | 1
  // The seconds this tap skips by: negative back, positive on.
  by: number
  // The seconds this run has skipped so far, for the mark over the picture (10, 20, 30… back; 30, 60, 90… on).
  total: number
  // The skip begins: the controls the first tap may have brought go, so the picture and the mark are all there is.
  begins: boolean
}
export function tapRun(prev: TapRun | null, tap: { at: number; side: Side }): RunStep {
  const skipping = !!prev && prev.count > 1
  const inTime = !!prev && tap.at >= prev.at && tap.at - prev.at <= (skipping ? MORE_TAPS_MS : DOUBLE_TAP_MS)
  if (!prev || !inTime || tap.side === 'middle' || (tap.side !== prev.side && !skipping)) return { run: { ...tap, count: 1 }, skip: 0, by: 0, total: 0, begins: false }
  const count = tap.side === prev.side ? prev.count + 1 : 2
  const skip = tap.side === 'left' ? -1 : 1
  const step = skip < 0 ? BACK_SECONDS : FORWARD_SECONDS
  return { run: { ...tap, count }, skip, by: skip * step, total: (count - 1) * step, begins: !skipping }
}

// Subtitles the browser draws sit a number of text lines above the bottom of the picture. Three clears the bar on a
// computer or a TV; a phone on its side has a taller bar and smaller lines, so while the controls show it takes more.
// Never more than the picture has room for.
export function cueLift(controlsShowing: boolean, barPx: number, linePx: number, picturePx: number): number {
  if (!controlsShowing || linePx <= 0) return 3
  const most = Math.max(3, Math.floor((picturePx * 0.6) / linePx))
  return Math.min(most, Math.max(3, Math.ceil(barPx / linePx)))
}
