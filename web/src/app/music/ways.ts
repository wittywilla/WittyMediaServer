// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

import { tk } from '../../i18n'
import type { KaraokeWay } from '../api/client.generated'

/** A way the server can take the singer out of a song, as it names and explains it. */
export type VoiceWay = KaraokeWay

/** Said before it exists, greyed out, so that nobody looks for it: it can't be chosen and downloads nothing. A server
 *  that lists it itself is believed instead. */
const LATER: VoiceWay = { id: 'ai', name: tk('AI voice removal'), available: false, reason: tk('Coming later') }

/** The ways for a song or for the server, in the server's order, and the one to come; none before they are known. */
export const waysOf = (from: { ways: VoiceWay[] } | null | undefined): VoiceWay[] => {
  const ways = from?.ways ?? []
  return !ways.length || ways.some((w) => w.id === LATER.id) ? ways : [...ways, LATER]
}
