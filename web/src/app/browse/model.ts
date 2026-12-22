// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The rules of the browsing pages the app draws itself (model.test.mjs). Pure.

import type { Account, Collection, CollectionRule, Video } from '../api/client.generated'

/** Only an adult or administrator makes collections. Not known is may not. */
export const mayCreate = (me: Pick<Account, 'role'> | null | undefined): boolean => me?.role === 'admin' || me?.role === 'adult'

/** Its owner or an administrator changes a collection; Watch later (a system list) is nobody's to change or delete. */
export const mayChange = (c: Pick<Collection, 'mine' | 'system'> | null | undefined, me: Pick<Account, 'role'> | null | undefined): boolean =>
  !!c && !c.system && mayCreate(me) && (c.mine || me?.role === 'admin')

export type RuleDraft = {
  libraryTypes: string[]; genres: string; tags: string; search: string; artist: string
  yearFrom: string; yearTo: string; ratingMin: string; days: string
  watched: string; sort: string; desc: boolean; limit: string; liked: boolean; episodes: boolean
}

export const draftOf = (r?: CollectionRule): RuleDraft => ({
  libraryTypes: r?.libraryTypes ?? [], genres: (r?.genres ?? []).join(', '), tags: (r?.tags ?? []).join(', '), search: r?.search ?? '', artist: r?.artist ?? '',
  yearFrom: String(r?.yearFrom ?? ''), yearTo: String(r?.yearTo ?? ''), ratingMin: String(r?.ratingMin ?? ''), days: String(r?.addedWithinDays ?? ''),
  watched: r?.watched ?? '', sort: r?.sort ?? 'added', desc: r ? !!r.desc : true, limit: String(r?.limit ?? 100), liked: !!r?.liked, episodes: !!r?.episodes,
})

export const listed = (text: string): string[] => text.split(',').map((x) => x.trim()).filter(Boolean)

const within = (text: string, min: number, max: number): number | undefined => {
  const n = Number(text)
  return text.trim() === '' || !Number.isFinite(n) ? undefined : Math.min(max, Math.max(min, n))
}
const whole = (n: number | undefined) => (n === undefined ? undefined : Math.round(n))

/** The rule to send. `keep` is the rule being edited: what this form doesn't show (libraries, lengths) stays. */
export function ruleOf(d: RuleDraft, keep: CollectionRule = {}): CollectionRule {
  const r: CollectionRule = {
    ...keep,
    libraryTypes: d.libraryTypes, genres: listed(d.genres), tags: listed(d.tags), search: d.search.trim(), artist: d.artist.trim(),
    yearFrom: whole(within(d.yearFrom, 1800, 3000)), yearTo: whole(within(d.yearTo, 1800, 3000)), ratingMin: within(d.ratingMin, 0, 10),
    addedWithinDays: whole(within(d.days, 0, 100000)), watched: d.watched, sort: d.sort, desc: d.desc, limit: whole(within(d.limit, 1, 500)) ?? 100,
    liked: d.liked, episodes: d.episodes,
  }
  for (const [k, v] of Object.entries(r)) if (v === undefined || v === '' || (Array.isArray(v) && !v.length)) delete r[k as keyof CollectionRule]
  return r
}

/** Libraries whose pages the app draws itself. */
export const videoKind = (kind: string | undefined): 'shorts' | 'channels' | null =>
  kind === 'shorts' ? 'shorts' : kind === 'channels' || kind === 'musicvideos' ? 'channels' : null

/** A creator's video's own page. */
export const videoPath = (id: string) => `/video/${encodeURIComponent(id)}`
export const creatorPath = (id: string) => `/creator/${encodeURIComponent(id)}`

/** A video's address on the site it came from, only when it is a web address. */
export const sourceOf = (v: Pick<Video, 'sourceUrl'>): string | null => (v.sourceUrl && /^https?:\/\//i.test(v.sourceUrl) ? v.sourceUrl : null)
