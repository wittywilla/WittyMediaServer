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

// A double tap on the left or right third of the picture skips back or on, as on other streaming apps; each more tap
// in the run skips again. The middle third has no double tap: two taps there are two taps.
export const DOUBLE_TAP_MS = 300
export const SKIP_SECONDS = 10
export type Side = 'left' | 'middle' | 'right'
export const sideOf = (fraction: number): Side => (fraction < 1 / 3 ? 'left' : fraction > 2 / 3 ? 'right' : 'middle')
// What is remembered between taps: when and where the last one was, how many the run has had, and whether the
// controls were hidden before the run's first tap. That tap showed or hid them at once, with no wait to see whether
// a second follows; a run that turns out to be a skip puts them back as they were.
export type TapRun = { at: number; side: Side; count: number; hiddenBefore: boolean }
export type RunStep = {
  run: TapRun
  // 0: a single tap (do what pictureTap says). -1 or 1: skip back or on by SKIP_SECONDS.
  skip: -1 | 0 | 1
  // The seconds this run has skipped so far, for the mark over the picture (10, 20, 30…).
  total: number
  // On the run's second tap only: put the controls back as they were before the first.
  restoreHidden: boolean | null
}
export function tapRun(prev: TapRun | null, tap: { at: number; side: Side; hidden: boolean }): RunStep {
  const goesOn = !!prev && tap.side !== 'middle' && tap.side === prev.side && tap.at >= prev.at && tap.at - prev.at <= DOUBLE_TAP_MS
  if (!goesOn || !prev) return { run: { at: tap.at, side: tap.side, count: 1, hiddenBefore: tap.hidden }, skip: 0, total: 0, restoreHidden: null }
  const count = prev.count + 1
  return {
    run: { ...prev, at: tap.at, count },
    skip: tap.side === 'left' ? -1 : 1,
    total: (count - 1) * SKIP_SECONDS,
    restoreHidden: count === 2 ? prev.hiddenBefore : null,
  }
}

// Subtitles the browser draws sit a number of text lines above the bottom of the picture. Three clears the bar on a
// computer or a TV; a phone on its side has a taller bar and smaller lines, so while the controls show it takes more.
// Never more than the picture has room for.
export function cueLift(controlsShowing: boolean, barPx: number, linePx: number, picturePx: number): number {
  if (!controlsShowing || linePx <= 0) return 3
  const most = Math.max(3, Math.floor((picturePx * 0.6) / linePx))
  return Math.min(most, Math.max(3, Math.ceil(barPx / linePx)))
}
