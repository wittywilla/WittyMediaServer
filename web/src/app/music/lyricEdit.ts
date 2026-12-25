// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The arithmetic of timing a song's lyrics: reading and writing times, moving lines, and putting them into a
// .wittyaudio's manifest without losing what else it holds. Pure; times are in milliseconds (lyricEdit.test.mjs).

export type Word = { at: number; text: string }
type Entry = Record<string, unknown>
export type Line = {
  key: number
  text: string
  /** Null until it has been marked. */
  start: number | null
  /** Only where the line ends before the next one starts. */
  end: number | null
  words: Word[]
  /** The line as the file had it: its id, singers and whatever else comes back unchanged. */
  kept?: Entry
}

export const NUDGE = 200
const MOST = 604_800_000

let keys = 0
export const newLine = (text: string, more: Partial<Line> = {}): Line => ({ key: ++keys, text, start: null, end: null, words: [], ...more })

/** m:ss.s, or h:mm:ss.s. */
export function showTime(ms: number): string {
  const tenths = Math.max(0, Math.round(ms / 100))
  const h = Math.floor(tenths / 36_000), m = Math.floor(tenths / 600) % 60, s = Math.floor(tenths / 10) % 60
  const two = (n: number) => String(n).padStart(2, '0')
  return (h ? `${h}:${two(m)}` : String(m)) + `:${two(s)}.${tenths % 10}`
}

/** "1:02.5", "62.5", "1:00:02" or "1:02,5". Null for anything else. */
export function parseTime(text: string): number | null {
  const parts = text.trim().replace(',', '.').split(':')
  if (parts.length > 3 || !parts.every((p, i) => (i === parts.length - 1 ? /^\d+(\.\d{0,3})?$/ : /^\d+$/).test(p))) return null
  if (parts.length > 1 && Number(parts[parts.length - 1]) >= 60) return null
  const ms = Math.round(parts.reduce((sum, p) => sum * 60 + Number(p), 0) * 1000)
  return ms <= MOST ? ms : null
}

const clamp = (ms: number) => Math.max(0, Math.min(MOST, Math.round(ms)))

/** The line with its start at `ms`, its end and words moved as far. A line without a time only gets one. */
export function moveTo(line: Line, ms: number): Line {
  const to = clamp(ms)
  if (line.start === null) return { ...line, start: to, end: null, words: [] }
  const by = to - line.start
  return { ...line, start: to, end: line.end === null ? null : clamp(line.end + by), words: line.words.map((w) => ({ ...w, at: clamp(w.at + by) })) }
}

export const nudge = (line: Line, by: number): Line => (line.start === null ? line : moveTo(line, line.start + by))
export const shiftAll = (lines: readonly Line[], by: number) => lines.map((l) => nudge(l, by))

/** A tap: line `i` starts now. What it had of an end and word times was for another moment. */
export const tapped = (lines: readonly Line[], i: number, ms: number) => lines.map((l, n) => (n === i ? { ...l, start: clamp(ms), end: null, words: [] } : l))

/** The line being sung at `ms`: the latest start not after it, or -1. Lines need not be in order yet. */
export function lineNow(lines: readonly Line[], ms: number): number {
  let at = -1
  let best = -1
  lines.forEach((l, i) => { if (l.start !== null && l.start <= ms && l.start >= best) { best = l.start; at = i } })
  return at
}

export const allTimed = (lines: readonly Line[]) => lines.every((l) => l.start !== null)
/** By time, once every line has one; until then, as written. */
export const ordered = (lines: readonly Line[]) => (allTimed(lines) ? [...lines].sort((a, b) => a.start! - b.start!) : [...lines])

/** A line's words, each with the space after it, so that they join up to the line. */
export const wordsOf = (text: string): string[] => text.trim().match(/\S+\s*/g) ?? []

/** The line with other words to say. Its word times were for the old ones. */
export function retext(line: Line, text: string): Line {
  return text === line.text ? line : { ...line, text, words: [] }
}

const STAMP = /^\s*\[(\d{1,3}):(\d{1,2})(?:[.:](\d{1,3}))?\]/

/**
 * Words typed or pasted, one line each. A line that was there before keeps its times; a pasted [mm:ss.xx] is taken as
 * its start.
 */
export function fromText(text: string, before: readonly Line[] = []): Line[] {
  const left = [...before]
  const out: Line[] = []
  for (const raw of text.split(/\r\n|\r|\n/)) {
    let words = raw
    let at: number | null = null
    // "[00:12.00][00:45.50] words" is taken at its first time.
    for (let m = STAMP.exec(words); m; m = STAMP.exec(words)) {
      at ??= clamp((Number(m[1]) * 60 + Number(m[2]) + Number('0.' + (m[3] ?? '0'))) * 1000)
      words = words.slice(m[0].length)
    }
    words = words.trim().slice(0, 1000)
    if (!words || /^\[[a-z]+:.*\]$/i.test(words)) continue
    const found = left.findIndex((l) => l.text === words)
    if (found >= 0) {
      const [old] = left.splice(found, 1)
      out.push(at === null ? old : moveTo(old, at))
    } else out.push(newLine(words, { start: at }))
  }
  return out
}

export const asText = (lines: readonly Line[]) => lines.map((l) => l.text).join('\n')

// ------------------------------------------------------------------ what the song has, and what is saved

const entry = (v: unknown): Entry | null => (v && typeof v === 'object' && !Array.isArray(v) ? v as Entry : null)
const list = (v: unknown): Entry[] => (Array.isArray(v) ? v.map(entry).filter((e): e is Entry => !!e) : [])
/** A time in a file: seconds, or a clock text. */
const fileTime = (v: unknown): number | null => (typeof v === 'number' ? clamp(v * 1000) : typeof v === 'string' ? parseTime(v) : null)
const wordsIn = (manifest: Entry | undefined) => list(manifest?.lyrics).find((l) => l.kind === 'words')

function fileLine(e: Entry, offset: number): Line {
  const at = (v: unknown) => { const ms = fileTime(v); return ms === null ? null : clamp(ms + offset) }
  const words = list(e.syllables).flatMap((s) => { const t = at(s.start); return t === null || typeof s.text !== 'string' ? [] : [{ at: t, text: s.text }] })
  return newLine(typeof e.text === 'string' ? e.text : '', { start: at(e.start), end: at(e.end), words, kept: e })
}

export type Heard = {
  source: string
  synced: boolean
  lines: readonly { atMs: number; endMs?: number; text: string; words: readonly { atMs: number; text: string }[] }[]
  plain: string
  offsetMs: number
}

/** Where to start from: the lyrics the song has now, as they are heard, with what the file says about each line. */
export function starting(heard: Heard | null, manifest?: Entry): Line[] {
  const inFile = list(wordsIn(manifest)?.lines)
  if (heard?.source === 'wittyaudio' && inFile.length) return inFile.map((e) => fileLine(e, heard.offsetMs))
  const offset = heard?.offsetMs ?? 0
  const lines = heard?.synced
    ? heard.lines.map((l, i) => newLine(l.text, {
      start: clamp(l.atMs + offset),
      end: l.endMs === undefined || l.endMs === heard.lines[i + 1]?.atMs ? null : clamp(l.endMs + offset),
      words: l.words.map((w) => ({ at: clamp(w.atMs + offset), text: w.text })),
    })).filter((l) => l.text.trim())
    : fromText(heard?.plain || (typeof wordsIn(manifest)?.plain === 'string' ? wordsIn(manifest)!.plain as string : ''))
  // Ids, singers and background voices carry over to the same words.
  const left = [...inFile]
  return lines.map((l) => {
    const i = left.findIndex((e) => e.text === l.text)
    return i < 0 ? l : { ...l, kept: left.splice(i, 1)[0] }
  })
}

const seconds = (ms: number) => Math.round(ms) / 1000

/** A line of the file. A syllable keeps its end when its moment hasn't changed. */
function saved(line: Line, id: string): Entry {
  const { start: _start, end: _end, syllables: was, ...rest } = line.kept ?? {}
  const out: Entry = { ...rest, id }
  if (line.start !== null) out.start = seconds(line.start)
  if (line.end !== null && line.start !== null && line.end > line.start) out.end = seconds(line.end)
  out.text = line.text
  if (line.words.length && line.words.map((w) => w.text).join('') === line.text) {
    const old = list(was)
    out.syllables = line.words.slice(0, 400).map((w, i) => {
      const next = line.words[i + 1]?.at
      const s: Entry = { start: seconds(w.at), text: w.text }
      const end = fileTime(old[i]?.end)
      if (old[i]?.text === w.text && fileTime(old[i]?.start) === w.at && end !== null && end > w.at && (next === undefined || end <= next)) s.end = seconds(end)
      return s
    })
  }
  return out
}

function idsIn(v: unknown, out: Set<string>): Set<string> {
  if (Array.isArray(v)) v.forEach((x) => idsIn(x, out))
  else if (entry(v)) for (const [k, x] of Object.entries(v as Entry)) { if (k === 'id' && typeof x === 'string') out.add(x); else idsIn(x, out) }
  return out
}

/** The manifest to save: the file's own, with these as its words. Everything else in it stays. */
export function manifestWith(manifest: Entry | undefined, lines: readonly Line[]): Entry {
  const out: Entry = { format: 'wittyaudio', version: 2, ...manifest }
  const texts = [...list(out.lyrics)]
  const at = texts.findIndex((l) => l.kind === 'words')
  const taken = idsIn(out, new Set())
  let n = 0
  const free = (stem: string) => { let id = ''; do id = `${stem}-${++n}`; while (taken.has(id)); taken.add(id); return id }
  const { lines: _lines, file: _file, plain: _plain, ...old } = at < 0 ? {} as Entry : texts[at]
  const used = new Set<string>()
  const words: Entry = {
    ...old,
    id: typeof old.id === 'string' ? old.id : taken.has('words') ? free('words') : 'words',
    kind: 'words',
    lines: ordered(lines).filter((l) => l.text.trim()).map((l) => {
      const had = l.kept?.id
      const id = typeof had === 'string' && !used.has(had) ? had : free('line')
      used.add(id)
      return saved(l, id)
    }),
  }
  if (at < 0) texts.unshift(words)
  else texts[at] = words
  out.lyrics = texts
  return out
}
