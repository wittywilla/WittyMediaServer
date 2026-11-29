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
