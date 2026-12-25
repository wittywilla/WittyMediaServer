// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What a .wittyinfo or .wittyaudio holds, counted, so it can be said in plain words and two files compared. Pure.

export type Count = { key: Part; n: number }
export type Part = 'details' | 'pictures' | 'skips' | 'scenes' | 'content' | 'subtitles' | 'languages' | 'lyrics' | 'people' | 'extras' | 'notes' | 'other'

const HAVE: Partial<Record<Part, string[]>> = {
  details: ['details', 'work'], pictures: ['pictures'], skips: ['segments'], scenes: ['chapters'], content: ['filters'],
  subtitles: ['subtitles'], languages: ['translations'], lyrics: ['lyrics'], people: ['people', 'credits'],
  extras: ['extras', 'clips'], notes: ['notes', 'trivia', 'commentaries'],
}
/** Said about the file itself, not about the title. */
const ABOUT = ['format', 'version', 'scope', 'id', 'language', 'cuts', 'record', 'origins', 'extensions', 'absent']

const size = (v: unknown): number => (Array.isArray(v) ? v.length : v && typeof v === 'object' ? Object.keys(v).length : v === undefined || v === '' ? 0 : 1)

export function summary(manifest: Record<string, unknown> | undefined): Count[] {
  if (!manifest) return []
  const known = new Set(ABOUT)
  const out: Count[] = []
  for (const [key, fields] of Object.entries(HAVE) as [Part, string[]][]) {
    fields.forEach((f) => known.add(f))
    const n = fields.reduce((sum, f) => sum + size(manifest[f]), 0)
    if (n) out.push({ key, n })
  }
  const rest = Object.keys(manifest).filter((k) => !known.has(k) && size(manifest[k])).length
  if (rest) out.push({ key: 'other', n: rest })
  return out
}

export type Change = { key: Part; before: number; after: number; changed: boolean }

/** Part by part, what taking the new file in would do. */
export function changes(now: Record<string, unknown> | undefined, next: Record<string, unknown> | undefined): Change[] {
  const a = summary(now), b = summary(next)
  const keys = [...new Set([...a, ...b].map((c) => c.key))]
  const text = (m: Record<string, unknown> | undefined, key: Part) => JSON.stringify((HAVE[key] ?? []).map((f) => m?.[f]))
  return keys.map((key) => {
    const before = a.find((c) => c.key === key)?.n ?? 0, after = b.find((c) => c.key === key)?.n ?? 0
    return { key, before, after, changed: before !== after || text(now, key) !== text(next, key) }
  })
}
