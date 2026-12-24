// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the relay's page says, from what the server reports.
import { t, tn } from '../../../i18n'
import type { P2pRelay } from '../../api/client.generated'

type Said = { tone: 'ok' | 'warn' | 'fail' | 'wait' | 'off'; title: string; text: string; next: 'code' | 'on' | 'away' | 'port' | 'none' }

export function relaySays(r: P2pRelay, away: boolean): Said {
  if (!away) return { tone: 'off', title: t('The relay needs Away from home'), text: t('This server isn’t connected to anything outside your home. Turn on Away from home first; the relay comes with it.'), next: 'away' }
  if (!r.on) return { tone: 'off', title: t('The relay is off'), text: t('Friends’ servers can’t use yours as their way in. Your own devices don’t need it.'), next: 'on' }
  if (r.reached === 'no') return { tone: 'warn', title: t('Friends can’t reach it'), text: t('Your router or internet provider lets nobody in from outside, so a relay here can’t help anyone. It works once a port is open on your router, or your internet has IPv6. Your own devices have other ways in.'), next: 'port' }
  if (r.reached !== 'yes') return { tone: 'wait', title: t('Finding out whether friends can reach it'), text: t('Other computers are asked to try. This takes a few minutes after the server starts.'), next: 'none' }
  if (r.servers.length) return { tone: 'ok', title: tn('One friend’s server uses it', '{count} friends’ servers use it', r.servers.length), text: t('It can be reached from outside. Another computer tried it.'), next: 'none' }
  if (r.codes.length) return { tone: 'ok', title: t('Ready'), text: t('It can be reached from outside. Another computer tried it. No friend’s server is connected at the moment.'), next: 'none' }
  return { tone: 'ok', title: t('Ready to help a friend'), text: t('It can be reached from outside. Another computer tried it. Make a code, and give it to a friend whose server can’t be reached.'), next: 'code' }
}

/** Kilobits a second, as people know them. */
export const speedWord = (kbps: number) => !kbps ? t('No limit') : kbps < 1000 ? t('{n} kbit/s', { n: kbps }) : t('{n} Mbit/s', { n: Math.round(kbps / 100) / 10 })

/** The choices, and the one that is set when it is none of them: in order, "no limit" last. */
export const choicesWith = (list: number[], now: number) => [...new Set([...list, now])].sort((a, b) => (a || Infinity) - (b || Infinity))
