// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

import type { KaraokeWay } from '../api/client.generated'

/** A way the server can take the singer out of a song, as it names and explains it. */
export type VoiceWay = KaraokeWay

/** The ways for a song or for the server, in the server's order; none before they are known. */
export const waysOf = (from: { ways: VoiceWay[] } | null | undefined): VoiceWay[] => from?.ways ?? []
