// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The music player's position bar under a finger or a mouse: while it is held, the knob and the time follow and the
// song plays on where it was; the place is asked for once, on release. A song that jumped about under a thumb looking
// for the chorus is what this replaces. A keyboard's arrows have no "held": each press seeks at once.
export type Scrub = { held: boolean; at: number | null }

export const scrubStart = (): Scrub => ({ held: true, at: null })
// A new value from the bar: remembered while held, asked for at once otherwise.
export function scrubInput(s: Scrub, value: number): { scrub: Scrub; seek: number | null } {
  return s.held ? { scrub: { held: true, at: value }, seek: null } : { scrub: s, seek: value }
}
// Let go (or the press was taken away): the place it was let go at, if it moved.
export function scrubEnd(s: Scrub): { scrub: Scrub; seek: number | null } {
  return { scrub: { held: false, at: null }, seek: s.held ? s.at : null }
}
// What the bar shows: where the finger is while it's held, else where the song is.
export const scrubShown = (s: Scrub, time: number) => (s.held && s.at != null ? s.at : time)
