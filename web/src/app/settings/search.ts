// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Finding a page of Settings by what someone types. Nothing is drawn here.

export type Findable = { line: { id: string; to: string; title: string }; group: string; words: string }

/** Letters as they are compared: lower case, without accents, so "resume" finds "Résumé". */
export const plain = (text: string): string => text.normalize('NFKD').replace(/[\p{M}\u2068\u2069]/gu, '').toLowerCase()

/**
 * The lines every typed word is found in, best first: a title that starts with what was typed, then a title that
 * holds it, then the other words. Lines that open the same address are listed once.
 */
export function find<T extends Findable>(all: T[], query: string): T[] {
  const words = plain(query).split(/\s+/).filter(Boolean)
  if (!words.length) return []
  const scored: { item: T; score: number; at: number }[] = []
  all.forEach((item, at) => {
    const title = plain(item.line.title)
    const rest = plain(item.words)
    let score = 0
    for (const w of words) {
      if (title.startsWith(w)) score += 3
      else if (title.split(/\s+/).some((part) => part.startsWith(w))) score += 2
      else if (title.includes(w) || rest.split(/\s+/).some((part) => part.startsWith(w))) score += 1
      else return
    }
    scored.push({ item, score, at })
  })
  scored.sort((a, b) => b.score - a.score || a.at - b.at)
  const seen = new Set<string>()
  return scored.map((s) => s.item).filter((item) => (seen.has(item.line.to) ? false : (seen.add(item.line.to), true)))
}
