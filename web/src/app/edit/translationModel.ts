// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The sums of "Translations" (translationModel.test.mjs): which texts a title's .wittyinfo (or what the server has)
// offers to translate, what has been written in each language, and writing that back into the file while keeping
// everything else. No drawing, no calls.

export type Entry = Record<string, unknown>
export type Words = Record<string, string>
export type Language = { details: Words; entries: Record<string, Words> }
/** original: the language of the file's own words, '' if not said. An entry is named by its id, or "@list.n" before it has one. */
export type Work = { original: string; languages: Record<string, Language> }
export type Group = 'title' | 'more' | 'scenes' | 'parts' | 'marks' | 'pictures' | 'extras' | 'disc' | 'notes' | 'text'
export const GROUPS: Group[] = ['title', 'more', 'scenes', 'parts', 'marks', 'pictures', 'extras', 'disc', 'notes', 'text']

/** One text that can be said in another language. ref is null for one of the details. */
export type Row = { group: Group; ref: string | null; field: string; original: string; long: boolean; at: number | null; kind: string; n: number }

const FIELDS = ['title', 'label', 'description', 'note', 'text', 'alt', 'about']
const LONG = ['overview', 'description', 'note', 'text', 'alt', 'about']
const MAIN = ['title', 'tagline', 'overview']
const MORE = ['sortTitle', 'edition', 'collection']
/** Lists whose entries the format gives an id: one without gets it when a translation is written for it. */
const IDS = ['chapters', 'segments', 'filters', 'safety', 'pictures', 'trivia', 'extras', 'appearances']
const SKIPPED = ['format', 'version', 'translations', 'extensions', 'record', 'details', 'work', 'language']

const obj = (v: unknown): Entry => (v && typeof v === 'object' && !Array.isArray(v) ? v as Entry : {})
const str = (v: unknown): string => (typeof v === 'string' ? v : '')
const strings = (v: unknown): Words => Object.fromEntries(Object.entries(obj(v)).filter((e): e is [string, string] => typeof e[1] === 'string'))

export function read(manifest: Entry | undefined): Work {
  const m = obj(manifest)
  const languages: Record<string, Language> = {}
  for (const [code, t] of Object.entries(obj(m.translations))) {
    const entries = Object.fromEntries(Object.entries(obj(obj(t).entries)).map(([id, w]) => [id, strings(w)]))
    languages[code] = { details: strings(obj(t).details), entries }
  }
  return { original: str(m.language), languages }
}

const groupOf = (top: string, path: string[]): Group => {
  if (top === 'chapters') return 'scenes'
  if (top === 'segments') return 'parts'
  if (top === 'filters' || top === 'filterSets' || top === 'safety') return 'marks'
  if (top === 'pictures' || top === 'clips') return 'pictures'
  if (top === 'extras' || top === 'subtitles') return 'extras'
  if (top === 'disc') return path.includes('segments') ? 'parts' : 'disc'
  if (top === 'commentaries' || top === 'access') return 'text'
  return 'notes'
}

const clockStart = (v: unknown): number | null => (typeof v === 'number' && v >= 0 ? v : null)

/** Every text there is to translate. shown: what the server has for the title, used where the file says nothing. */
export function rows(manifest: Entry | undefined, shown: Entry | undefined, work: Work): Row[] {
  const m = obj(manifest)
  const details = obj(m.details)
  const out: Row[] = []
  const said = (field: string) => Object.values(work.languages).some((l) => l.details[field])
  for (const field of [...MAIN, ...MORE]) {
    const original = str(details[field]) || str(obj(shown)[field])
    if (!original && !said(field) && field !== 'title' && field !== 'overview') continue
    out.push({ group: MAIN.includes(field) ? 'title' : 'more', ref: null, field, original, long: LONG.includes(field), at: null, kind: '', n: 0 })
  }
  const counts: Partial<Record<Group, number>> = {}
  const walk = (v: unknown, top: string, path: string[]) => {
    if (Array.isArray(v)) { v.forEach((x, i) => walk(x, top, [...path, String(i)])); return }
    if (!v || typeof v !== 'object') return
    const e = v as Entry
    const listed = path.length === 1 && IDS.includes(top)
    const ref = str(e.id) || (listed ? '@' + top + '.' + path[0] : '')
    if (ref) {
      const group = groupOf(top, path)
      const fields = FIELDS.filter((f) => str(e[f]))
      if (fields.length) {
        const n = (counts[group] = (counts[group] ?? 0) + 1)
        for (const field of fields) out.push({ group, ref, field, original: str(e[field]), long: LONG.includes(field), at: clockStart(e.start), kind: str(e.type) || str(e.category) || str(e.kind), n })
      }
    }
    for (const [k, x] of Object.entries(e)) walk(x, top, [...path, k])
  }
  for (const [key, value] of Object.entries(m)) if (!SKIPPED.includes(key)) walk(value, key, [])
  return out
}

export const wordOf = (work: Work, code: string, row: Row): string => {
  const l = work.languages[code]
  return (row.ref === null ? l?.details[row.field] : l?.entries[row.ref]?.[row.field]) ?? ''
}

/** The work with one text written ('' takes it out). */
export function say(work: Work, code: string, row: Row, value: string): Work {
  const l = work.languages[code] ?? { details: {}, entries: {} }
  const set = (words: Words) => {
    const next = { ...words }
    if (value) next[row.field] = value; else delete next[row.field]
    return next
  }
  let next: Language
  if (row.ref === null) next = { ...l, details: set(l.details) }
  else {
    const entries = { ...l.entries }
    const words = set(entries[row.ref] ?? {})
    if (Object.keys(words).length) entries[row.ref] = words; else delete entries[row.ref]
    next = { ...l, entries }
  }
  return { ...work, languages: { ...work.languages, [code]: next } }
}

/** How many texts there are to write, and how many a language has. Only texts that have an original count. */
export function progress(all: Row[], work: Work, code: string): { done: number; total: number } {
  const asked = all.filter((r) => r.original)
  return { done: asked.filter((r) => wordOf(work, code, r).trim()).length, total: asked.length }
}

export const addLanguage = (work: Work, code: string): Work => ({ ...work, languages: { ...work.languages, [code]: work.languages[code] ?? { details: {}, entries: {} } } })

export function removeLanguage(work: Work, code: string): Work {
  const languages = { ...work.languages }
  delete languages[code]
  return { ...work, languages }
}

/** A tag in its usual form, or null for what is not one ("German" is not; "de", "pt-br" and "zh-Hant" are). */
export function tagOf(typed: string): string | null {
  const parts = typed.trim().split(/[-_]/)
  if (!/^[A-Za-z]{2,3}$/.test(parts[0] ?? '') || parts.slice(1).some((p) => !/^[A-Za-z0-9]{2,8}$/.test(p))) return null
  return parts.map((p, i) => (!i ? p.toLowerCase() : p.length === 4 ? p[0].toUpperCase() + p.slice(1).toLowerCase() : p.length === 2 ? p.toUpperCase() : p.toLowerCase())).join('-')
}

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b)

export const changed = (saved: Work, now: Work): boolean =>
  saved.original !== now.original || !same(Object.keys(saved.languages).sort(), Object.keys(now.languages).sort())
    || Object.keys(now.languages).some((c) => !sameLanguage(saved.languages[c], now.languages[c]))

const ordered = (w: Words) => Object.keys(w).sort().map((k) => [k, w[k]])
const flat = (l: Language) => [ordered(l.details), Object.keys(l.entries).sort().map((id) => [id, ordered(l.entries[id])])]
const sameLanguage = (a: Language | undefined, b: Language) => !!a && same(flat(a), flat(b))

/** Every id anywhere in a file: a new one must not be any of them. */
function idsIn(v: unknown, out: Set<string>): Set<string> {
  if (Array.isArray(v)) v.forEach((x) => idsIn(x, out))
  else if (v && typeof v === 'object') for (const [k, x] of Object.entries(v)) { if (k === 'id' && typeof x === 'string') out.add(x); else idsIn(x, out) }
  return out
}

/** Writes what changed between two sets of words into the file's own object, keeping its other keys. */
function merge(target: Entry, before: Words, after: Words) {
  for (const field of new Set([...Object.keys(before), ...Object.keys(after)])) {
    if (before[field] === after[field]) continue
    if (after[field]?.trim()) target[field] = after[field]; else delete target[field]
  }
}

/** The fresh file with what was changed here written into it; languages nobody touched stay as they are there. */
export function write(fresh: Entry | undefined, saved: Work, work: Work, version: number, format: 'wittyinfo' | 'wittyaudio' = 'wittyinfo'): Entry {
  const out: Entry = JSON.parse(JSON.stringify({ format, version, ...fresh })) as Entry
  if (saved.original !== work.original) { if (work.original) out.language = work.original; else delete out.language }
  const taken = idsIn(out, new Set())
  let n = 0
  const ids = new Map<string, string | null>()
  const idOf = (ref: string): string | null => {
    if (ref[0] !== '@') return ref
    if (ids.has(ref)) return ids.get(ref)!
    const [list, at] = ref.slice(1).split('.')
    const e = Array.isArray(out[list]) ? (out[list] as Entry[])[Number(at)] : undefined
    let id: string | null = null
    if (e && typeof e === 'object') {
      if (typeof e.id !== 'string') {
        do id = `${list[0]}${++n}`; while (taken.has(id))
        taken.add(id)
        e.id = id
      }
      id = e.id as string
    }
    ids.set(ref, id)
    return id
  }
  const all = { ...obj(out.translations) }
  for (const code of Object.keys(saved.languages)) if (!work.languages[code]) delete all[code]
  for (const [code, now] of Object.entries(work.languages)) {
    const was = saved.languages[code]
    if (was && sameLanguage(was, now)) continue
    const target = { ...obj(all[code]) }
    const before = was ?? { details: {}, entries: {} }
    const details = { ...obj(target.details) }
    merge(details, before.details, now.details)
    if (Object.keys(details).length) target.details = details; else delete target.details
    const entries = { ...obj(target.entries) }
    for (const ref of new Set([...Object.keys(before.entries), ...Object.keys(now.entries)])) {
      if (same(before.entries[ref], now.entries[ref])) continue
      const id = idOf(ref)
      if (!id) continue
      const words = { ...obj(entries[id]) }
      merge(words, before.entries[ref] ?? {}, now.entries[ref] ?? {})
      if (Object.keys(words).length) entries[id] = words; else delete entries[id]
    }
    if (Object.keys(entries).length) target.entries = entries; else delete target.entries
    all[code] = target
  }
  if (Object.keys(all).length) out.translations = all; else delete out.translations
  return out
}
