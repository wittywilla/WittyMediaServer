// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the Fix matches pages work out themselves: which tab an address means, which titles are sure enough to
// accept together, how a run of episodes is renumbered, and when naming rules can be saved. No drawing here.

import type { EpisodeNumber, EpisodeRow, MatchRule, QueueRow } from '../../api/client.generated'

/** The lists of titles, as the server names them (getMatchQueue's state), then the three pages beside them. */
export const QUEUES = ['review', 'unmatched', 'low', 'ok', 'manual', 'none', 'all'] as const
export const TABS = [...QUEUES, 'removed', 'history', 'rules'] as const
export type Queue = typeof QUEUES[number]
export type Tab = typeof TABS[number]

export const tabOf = (said: string | null): Tab => ((TABS as readonly string[]).includes(said || '') ? (said as Tab) : 'review')
export const isQueue = (tab: Tab): tab is Queue => (QUEUES as readonly string[]).includes(tab)

/** How many titles a page of the list holds. */
export const PAGE = 50
/** The page an address asks for, from 1; anything else is the first. */
export const pageOf = (said: string | null, total = Infinity): number => {
  const n = Number(said)
  const last = Math.max(1, Math.ceil(total / PAGE))
  return Number.isInteger(n) && n >= 1 ? Math.min(n, last) : 1
}

/** One title among the others: a film and a show can have the same number. */
export const keyOf = (row: Pick<QueueRow, 'target' | 'id'>) => row.target + ':' + row.id

/** A suggestion this sure is taken without a look. */
export const SURE = 90
export const sureOnes = (rows: QueueRow[]): QueueRow[] => rows.filter((r) => (r.suggestions[0]?.score ?? 0) >= SURE)

/** What accepting the first suggestion of each asks the server. Titles with none are left out. */
export const firstChoices = (rows: QueueRow[]) =>
  rows.filter((r) => r.suggestions.length).map((r) => ({ target: r.target, id: r.id, source: r.suggestions[0].source, sourceId: r.suggestions[0].id }))

/** A title that already has a match is kept as it is; one with none is left with no match. */
export const keeps = (row: Pick<QueueRow, 'source' | 'state'>): boolean => !!row.source && row.state !== 'unmatched'

/** The seasons a show's files are in, in order; files with no season come as -1, last. */
export const seasonsOf = (rows: EpisodeRow[]): number[] =>
  [...new Set(rows.map((r) => r.season ?? -1))].sort((a, b) => (a < 0 ? 1 : b < 0 ? -1 : a - b))

/** Moves every numbered episode of a season (or of all, with null) on or back by a number. One that would go below 1 stays. */
export function shifted(rows: EpisodeRow[], season: number | null, by: number): EpisodeRow[] {
  if (!by) return rows
  return rows.map((r) => {
    if (r.episode === undefined || (season !== null && (r.season ?? -1) !== season) || r.episode + by < 1) return r
    return { ...r, episode: r.episode + by, ...(r.episodeEnd === undefined ? {} : { episodeEnd: r.episodeEnd + by }) }
  })
}

/** Only the files whose numbers differ from what the server has. */
export function renumbered(was: EpisodeRow[], now: EpisodeRow[]): EpisodeNumber[] {
  const before = new Map(was.map((r) => [r.id, r]))
  return now.filter((r) => { const b = before.get(r.id); return !b || b.season !== r.season || b.episode !== r.episode || b.episodeEnd !== r.episodeEnd })
    .map((r) => ({ id: r.id, ...(r.season === undefined ? {} : { season: r.season }), ...(r.episode === undefined ? {} : { episode: r.episode }), ...(r.episodeEnd === undefined ? {} : { episodeEnd: r.episodeEnd }) }))
}

/** A rule as it is first added: look everywhere, no tags, not a bonus feature, on. */
export const newRule = (): MatchRule => ({ pattern: '', lookup: 'auto', tags: [], extra: '', enabled: true })

const plain = (r: MatchRule) => JSON.stringify([r.pattern.trim(), r.lookup || 'auto', (r.tags || []).map((x) => x.trim()).filter(Boolean), r.extra || '', r.enabled !== false])
/** Whether the rules differ from the saved ones, in what they say or in their order. */
export const rulesChanged = (saved: MatchRule[], now: MatchRule[]) => saved.length !== now.length || saved.some((r, i) => plain(r) !== plain(now[i]))
/** Rules can be saved once something changed and none has an empty pattern. */
export const canSaveRules = (saved: MatchRule[], now: MatchRule[]) => rulesChanged(saved, now) && now.every((r) => r.pattern.trim() !== '')
/** The rules as the server takes them. */
export const rulesToSend = (now: MatchRule[]): MatchRule[] =>
  now.map((r) => ({ pattern: r.pattern.trim(), lookup: r.lookup || 'auto', tags: (r.tags || []).map((x) => x.trim()).filter(Boolean), extra: r.extra || '', enabled: r.enabled !== false }))
/** Tags as they are typed, with commas between. */
export const tagsOf = (typed: string): string[] => typed.split(',').map((x) => x.trim()).filter(Boolean)
