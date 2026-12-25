// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Finding a page of Settings by what someone types. Nothing is drawn here.

export type Findable = { line: { id: string; to: string; title: string }; group: string; words: string }

/** Letters as they are compared: lower case, without accents, so "resume" finds "Résumé". */
export const plain = (text: string): string => text.normalize('NFKD').replace(/[\p{M}\u2068\u2069]/gu, '').toLowerCase()

// Whether two words are one slip apart: a letter wrong, missing, extra, or two next to each other the wrong way round.
function oneSlip(a: string, b: string): boolean {
  if (Math.abs(a.length - b.length) > 1) return false
  let i = 0
  while (i < a.length && a[i] === b[i]) i++
  if (i === a.length && i === b.length) return true
  const rest = (x: number, y: number) => a.slice(x) === b.slice(y)
  return rest(i + 1, i + 1) || rest(i + 1, i) || rest(i, i + 1) || (a[i] === b[i + 1] && a[i + 1] === b[i] && rest(i + 2, i + 2))
}

/** Whether a typed word, four letters or more, is one slip from the start of one of these words. */
export const nearly = (word: string, text: string): boolean =>
  word.length >= 4 && text.split(/[^\p{L}\p{N}]+/u).some((part) => [-1, 0, 1].some((d) => part.length >= word.length + d && oneSlip(word, part.slice(0, word.length + d))))

/**
 * The lines every typed word is found in, best first: a title that starts with what was typed, then a title that
 * holds it, then the other words. Lines that open the same address are listed once. When nothing is found as typed,
 * a word of four letters or more may have one letter wrong.
 */
export function find<T extends Findable>(all: T[], query: string): T[] {
  const found = match(all, query, false)
  return found.length ? found : match(all, query, true)
}

function match<T extends Findable>(all: T[], query: string, slips: boolean): T[] {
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
      else if (!(slips && (nearly(w, title) || nearly(w, rest)))) return
    }
    scored.push({ item, score, at })
  })
  scored.sort((a, b) => b.score - a.score || a.at - b.at)
  const seen = new Set<string>()
  return scored.map((s) => s.item).filter((item) => (seen.has(item.line.to) ? false : (seen.add(item.line.to), true)))
}
