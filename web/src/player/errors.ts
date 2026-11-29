// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// What went wrong in the player, in plain words with a way forward (design canvas: "When something goes wrong").
// The player passes what it knows: the message, and the browser's media error code when there is one (1 stopped,
// 2 network, 3 decode, 4 not supported).
export type PlayErrorKind = 'network' | 'decode' | 'unsupported' | 'ended' | 'subtitles' | 'other'
export type PlayError = { kind: PlayErrorKind; title: string; text: string; again: boolean; convert: boolean }

// Marks the words for translation; they're translated where they're shown, with tx(). (A local mark, so the tests
// can load this file without the app's i18n layer.)
const tk = <S extends string>(english: S): S => english

export function classifyPlayError(message: string, code?: number): PlayError {
  const m = message || ''
  if (/subtitle|captions?/i.test(m)) return { kind: 'subtitles', title: tk('The subtitles didn’t load'), text: tk('The picture and sound are fine. Try other subtitles, or turn them off.'), again: false, convert: false }
  if (/stream has ended|session (has )?(ended|expired)|ended on the server/i.test(m)) return { kind: 'ended', title: tk('The stream ended'), text: tk('The server stopped this stream. Start it again and it carries on from where you were.'), again: true, convert: false }
  if (code === 2 || /network|offline|timed? ?out|connection|failed to fetch|manifest|unreachable|50[234]\b/i.test(m)) return { kind: 'network', title: tk('Can’t reach the server'), text: tk('The connection dropped. Check that you are online, then try again: it picks up where you were.'), again: true, convert: false }
  if (code === 3 || /decode|corrupt|bufferAppend|demux/i.test(m)) return { kind: 'decode', title: tk('This can’t be shown here'), text: tk('This device couldn’t decode the picture or sound. Playing it converted usually works.'), again: true, convert: true }
  if (code === 4 || /not supported|can.?t be played|unsupported/i.test(m)) return { kind: 'unsupported', title: tk('This file can’t play here'), text: tk('This device doesn’t handle the file as it is. Playing it converted usually works.'), again: true, convert: true }
  // Anything else: plain words, never the player's own message (hls.js and browser names like bufferStalledError,
  // #868). The message is shown folded away, under "What the player said".
  return { kind: 'other', title: tk('This can’t play right now'), text: tk('Something went wrong while playing. Try again: it picks up where you were.'), again: true, convert: false }
}
