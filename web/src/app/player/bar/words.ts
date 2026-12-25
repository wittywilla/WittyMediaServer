// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The words and small rules of the player's bar: how a title plays, the chip that names the picture's size, the rows of
// the quality menu. Plain functions, so the bar's parts only draw.
import { num, t } from '../../../i18n'
import type { Playback, PlaybackRung } from '../../api/client.generated'
import { choiceOf, rate, rungId } from '../quality'

/** How the title reaches this device, for the line under its name. */
export function methodWords(method: Playback['method'] | undefined): string {
  return method === 'direct' ? t('Original file') : method === 'remux' ? t('Original quality') : method === 'transcode' ? t('Converting for this device') : ''
}

/** A picture's size as the chip says it: 4K, 1080p, 720p. */
export const sizeName = (height: number): string => (height >= 2000 ? '4K' : `${height}p`)

/** Per hour of watching, for the notes: "3.6 GB an hour". */
export function perHour(kbps: number): string {
  const gb = (kbps * 3600) / 8 / 1_000_000
  return gb >= 1 ? t('{n} GB an hour', { n: num(gb >= 10 ? Math.round(gb) : Number(gb.toFixed(1))) }) : t('{n} MB an hour', { n: num(Math.round(gb * 1000)) })
}

export type QualityRow = { value: string; label: string; note: string; badge?: string; on: boolean }

/**
 * The quality menu's rows for one title: Auto, Original, and the sizes it can be converted to, each with its data rate
 * and what an hour of it weighs. `chosen` is this device's choice (auto, original, a preset's name or a rung's id).
 */
export function qualityRows(playback: Pick<Playback, 'ladder' | 'source' | 'method'> | null, chosen: string): QualityRow[] {
  const src = playback?.source?.bitrateKbps
  const original = playback?.method === 'direct' && chosen === 'original' ? t('Plays directly') : src ? t('Full quality · about {rate}', { rate: rate(src, num) }) : t('Full quality')
  const rungs = (playback?.ladder ?? []).map((r: PlaybackRung) => ({ value: rungId(r), height: r.height, label: sizeName(r.height), note: t('about {rate} · {perHour}', { rate: rate(r.bitrateKbps, num), perHour: perHour(r.bitrateKbps) }) }))
  const all = [
    { value: 'auto', height: 0, label: t('Auto'), note: t('Adjusts to your connection and settings'), badge: t('Recommended') },
    { value: 'original', height: 0, label: t('Original'), note: original },
    ...rungs,
  ]
  const height = choiceOf(chosen).maxHeight
  const on = all.find((o) => o.value === chosen) ?? all.find((o) => !!height && o.height === height) ?? all[0]
  return all.map((o) => ({ value: o.value, label: o.label, note: o.note, badge: 'badge' in o ? o.badge : undefined, on: o === on }))
}

/** The chip's word: the size chosen, else the size of the file, else Auto. */
export function qualityChip(playback: Pick<Playback, 'source'> | null, chosen: string): string {
  const h = choiceOf(chosen).maxHeight
  if (h) return sizeName(h)
  const own = playback?.source?.height
  return own ? sizeName(own >= 2000 ? 2160 : own >= 1000 ? 1080 : own >= 700 ? 720 : own >= 470 ? 480 : own) : t('Auto')
}
