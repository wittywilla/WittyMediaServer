// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The music some presentations play beside their picture (a still, a slideshow), on its own clock: what to do with an
// answer's `music`. It is kept while its address stays the same, so a highlight moving or a picture changing never
// restarts the song, and stopped when an answer leaves it out.

export type MusicSource = { url: string; token: string }

/** What the answer's music (already made into a page address, or none) means for the music playing now. */
export function planMusic(current: MusicSource | null, answer: MusicSource | null): { next: MusicSource | null; changed: boolean } {
  if (!answer) return { next: null, changed: current !== null }
  if (current && current.url === answer.url) return { next: current, changed: false }
  return { next: answer, changed: true }
}
