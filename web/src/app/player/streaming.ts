// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { num, t } from '../../i18n'
import { getMyStreaming, type MyStreaming, type StreamingChoice } from '../api/client.generated'
import type { Http } from '../api/http'
import { PRESETS, rate } from './quality'

// The account's own choices, asked for once and kept a few minutes: every title that starts needs them.
const KEEP_MS = 5 * 60_000
let kept: { http: Http; at: number; answer: Promise<MyStreaming> } | null = null

export function myStreaming(http: Http): Promise<MyStreaming> {
  if (kept?.http === http && Date.now() - kept.at < KEEP_MS) return kept.answer
  const mine = { http, at: Date.now(), answer: getMyStreaming(http) }
  kept = mine
  mine.answer.catch(() => { if (kept === mine) kept = null })
  return mine.answer
}
/** The same for the player, which doesn't wait long: null when there is no answer in time, or none at all. */
export const streamingSoon = (http: Http, ms = 1500): Promise<MyStreaming | null> =>
  Promise.race([myStreaming(http).catch(() => null), new Promise<null>((done) => { setTimeout(() => done(null), ms) })])
export const forgetStreaming = () => { kept = null }

/** The choices to show in a list. `auto` is what leaving it to someone else is called there. */
export const qualityOptions = (auto: string) => [
  { value: 'auto', label: auto },
  { value: 'original', label: t('Original (no limit of my own)') },
  ...PRESETS.map((p) => ({ value: p.name, label: t('{name}, about {rate}', { name: p.name, rate: rate(p.kbps, num) }) })),
]

export function limitWords(l: Pick<StreamingChoice, 'maxHeight' | 'maxKbps'>): string {
  const size = l.maxHeight ? l.maxHeight + 'p' : '', most = l.maxKbps ? rate(l.maxKbps, num) : ''
  if (size && most) return t('up to {size}, {rate} at most', { size, rate: most })
  if (size) return t('up to {size}', { size })
  return most ? t('{rate} at most', { rate: most }) : t('No limit')
}
