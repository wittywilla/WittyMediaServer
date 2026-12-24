// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

/** A way the server can take the singer out of a song, as it names and explains it. */
export type VoiceWay = { id: string; name: string; available: boolean; reason: string }

// Drop the cast once the generated client has `ways` on KaraokeState and KaraokeStatus.
/** The ways for a song or for the server, in the server's order; none for a song that isn't a file. */
export const waysOf = (from: object | null | undefined): VoiceWay[] => (from as { ways?: VoiceWay[] } | null | undefined)?.ways ?? []
