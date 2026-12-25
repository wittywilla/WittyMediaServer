// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Which of what a search found is the one that was meant. Nothing is drawn here.

import { plain } from '../settings/search.ts'

// Without its article, so "lantern" is exactly "The Lantern".
const bare = (s: string) => s.replace(/^(the|an?) /, '')
const words = (s: string) => s.split(/[^\p{L}\p{N}]+/u).filter(Boolean)

/** 100 the title itself, 80 it starts like that, 60 every word starts one of its words, 0 found by something else. */
export function titleScore(title: string, query: string): number {
  const t = words(plain(title)).join(' ')
  const q = words(plain(query)).join(' ')
  // An article alone names nothing: whichever title is shortest would be it.
  if (!q || /^(the|an?)$/.test(q)) return 0
  if (t === q || bare(t) === q) return 100
  if (t.startsWith(q) || bare(t).startsWith(q)) return 80
  const parts = t.split(' ')
  return q.split(' ').every((w) => parts.some((p) => p.startsWith(w))) ? 60 : 0
}

// Between two found equally well, what is more often searched for.
const KINDS = ['movie', 'show', 'artist', 'person', 'album', 'video', 'track', 'book', 'comic', 'episode']
const rank = (kind: string) => { const at = KINDS.indexOf(kind); return at < 0 ? KINDS.length : at }

/** The best of these, or none when no name matches what was typed. */
export function best<T extends { kind: string; title: string }>(all: T[], query: string): T | undefined {
  let top: { item: T; score: number } | undefined
  for (const item of all) {
    const score = titleScore(item.title, query)
    if (!score) continue
    const better = !top || score > top.score || (score === top.score && (rank(item.kind) - rank(top.item.kind) || item.title.length - top.item.title.length) < 0)
    if (better) top = { item, score }
  }
  return top?.item
}
