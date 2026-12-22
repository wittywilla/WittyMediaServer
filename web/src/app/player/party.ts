// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the player is told when it plays for a watch party: play, pause, seek and speed are the room's, and the element
// is kept with it. The party's own code (../together) gives this; the player knows nothing else of parties.
import type { ReactNode } from 'react'
import type { Playback, SyncCommand } from '../api/client.generated'

/** The title's own clock: its place and length in seconds, whatever the element's clock says (a stream begun partway
 * starts its element at nought), and a move to a place of it on this device alone. */
export type TitleClock = { place: () => number; length: () => number; seek: (place: number) => void }

export type PartyLink = {
  /** Where the room is now, in seconds. */
  at: () => number
  paused: boolean
  rate: number
  /** Whether this member may play, pause and seek. */
  canControl: boolean
  /** Joined by itself, or the browser wants a press: nothing sounds until join. */
  needsPress: boolean
  join: () => void
  /** A command for everyone; refused with a word when this member may not. */
  send: (command: Omit<SyncCommand, 'member'>) => void
  /** Keeps the element with the room while this playback plays. Gives back how to stop. */
  follow: (video: HTMLVideoElement, playback: Playback, clock?: TitleClock) => () => void
  /** Who the room waits for, in words; "" when nobody. */
  waiting: string
  /** Buttons of the party for the player's top bar, and its panel beside the picture (null while shut). */
  buttons: ReactNode
  aside: ReactNode
}
