// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { num, t } from '../../i18n'
import { getMyStreaming, type MyStreaming, type PlaybackRung, type StreamingChoice } from '../api/client.generated'
import type { Http } from '../api/http'
import type { TrackWords } from './media'
import { choiceOf, PRESETS, rate, rungId } from './quality'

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

/**
 * The player's choices for one title: following the account, the file as it is, and the sizes the title can be converted
 * to (none where the server names none). `on` marks what was chosen; a choice made for another title marks its size.
 */
export function ladderOptions(auto: string, ladder: PlaybackRung[] | undefined, chosen: string) {
  const rungs = (ladder ?? []).map((r) => ({ value: rungId(r), height: r.height, label: t('{name}, about {rate}', { name: r.height + 'p', rate: rate(r.bitrateKbps, num) }) }))
  const all = [{ value: 'auto', label: auto, height: 0 }, { value: 'original', label: t('Original (no limit of my own)'), height: 0 }, ...rungs]
  const height = choiceOf(chosen).maxHeight
  const on = all.find((o) => o.value === chosen) ?? all.find((o) => !!height && o.height === height)
  return all.map((o) => ({ value: o.value, label: o.label, on: o === on }))
}

/** What a track's name is made of, in the person's language. */
export const trackWords = (): TrackWords => ({ track: (n) => t('Track {n}', { n }), forced: t('forced'), sdh: t('SDH'), commentary: t('Commentary') })

export function limitWords(l: Pick<StreamingChoice, 'maxHeight' | 'maxKbps'>): string {
  const size = l.maxHeight ? l.maxHeight + 'p' : '', most = l.maxKbps ? rate(l.maxKbps, num) : ''
  if (size && most) return t('up to {size}, {rate} at most', { size, rate: most })
  if (size) return t('up to {size}', { size })
  return most ? t('{rate} at most', { rate: most }) : t('No limit')
}
