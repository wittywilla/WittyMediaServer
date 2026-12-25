// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The sums of "Edit scenes and skips" (timelineModel.test.mjs): a title's .wittyinfo into rows on a timeline and back,
// keeping everything this editor does not show; moving and stretching them; what is wrong; undo. No drawing, no calls.

import { secondsOf } from './rules.ts'

export type Entry = Record<string, unknown>
export type Action = 'button' | 'auto' | 'mark'
export type SkipRow = { key: number; kind: string; start: number; end: number | null; action: Action; label: string; raw?: Entry }
export type SceneRow = { key: number; title: string; start: number; raw?: Entry }
export type MarkRow = { key: number; category: string; level: number; action: string; label: string; start: number; end: number; raw?: Entry }
export type Work = { skips: SkipRow[]; scenes: SceneRow[]; marks: MarkRow[]; absent: string[] }
export type Lane = 'skips' | 'scenes' | 'marks'

/** The kinds a player acts on; a file's other kinds are kept as they are and not shown. */
export const SKIP_KINDS = ['intro', 'recap', 'credits', 'preview', 'postcredits', 'commercial', 'custom']
/** A video has one of each of these: the first counts, for the credits the last. */
export const ONE_OF = ['intro', 'recap', 'credits', 'preview', 'postcredits']
/** The kinds "this video has no…" can rule out. */
export const ABSENT_KINDS = ['intro', 'recap', 'credits', 'preview', 'postcredits', 'commercial']

/** The shortest part, in seconds. */
export const SHORTEST = 0.1

export const usualAction = (kind: string): Action => (kind === 'postcredits' ? 'mark' : 'button')

const list = (v: unknown): Entry[] => (Array.isArray(v) ? v.filter((x): x is Entry => !!x && typeof x === 'object') : [])
const text = (v: unknown): string => (typeof v === 'string' ? v : '')
export const round = (seconds: number): number => Math.round(seconds * 1000) / 1000

/** A time as a file says it: seconds, or a clock text written by hand. */
export function timeOf(v: unknown): number | null {
  if (typeof v === 'number') return Number.isFinite(v) && v >= 0 ? v : null
  if (typeof v !== 'string') return null
  const s = secondsOf(v)
  return s === null || Number.isNaN(s) ? null : s
}

/** Times on another cut's clock are not this video's. */
function onBase(manifest: Entry, e: Entry): boolean {
  const base = list(manifest.cuts)[0]?.id
  return e.cut === undefined || e.cut === base
}

const isSkip = (m: Entry, e: Entry) => onBase(m, e) && SKIP_KINDS.includes(text(e.type)) && timeOf(e.start) !== null && (e.end === undefined || timeOf(e.end) !== null)
const isScene = (m: Entry, e: Entry) => onBase(m, e) && e.hidden !== true && typeof e.title === 'string' && timeOf(e.start) !== null
const isMark = (m: Entry, e: Entry) => onBase(m, e) && typeof e.category === 'string' && timeOf(e.start) !== null && timeOf(e.end) !== null

let keys = 0
export const newKey = () => { keys = Math.max(keys, Date.now()) + 1; return keys }

export function read(manifest: Entry | undefined): Work {
  const m = manifest ?? {}
  const skips = list(m.segments).filter((e) => isSkip(m, e)).map((e): SkipRow => {
    const kind = text(e.type)
    const action = text(e.action)
    return {
      key: newKey(), kind, start: timeOf(e.start)!, end: e.end === undefined ? null : timeOf(e.end),
      action: action === 'button' || action === 'auto' || action === 'mark' ? action : usualAction(kind), label: text(e.label), raw: e,
    }
  })
  const scenes = list(m.chapters).filter((e) => isScene(m, e)).map((e): SceneRow => ({ key: newKey(), title: text(e.title), start: timeOf(e.start)!, raw: e }))
  const marks = list(m.filters).filter((e) => isMark(m, e)).map((e): MarkRow => ({
    key: newKey(), category: text(e.category), level: typeof e.level === 'number' ? e.level : 0, action: text(e.action),
    label: text(e.label), start: timeOf(e.start)!, end: timeOf(e.end)!, raw: e,
  }))
  const absent = Array.isArray(m.absent) ? m.absent.filter((k): k is string => ABSENT_KINDS.includes(k as string)) : []
  return { skips: byStart(skips), scenes: byStart(scenes), marks: byStart(marks), absent }
}

export const byStart = <T extends { start: number }>(rows: T[]): T[] => [...rows].sort((a, b) => a.start - b.start)

/** What the server has in force that this file does not say: a mark set by hand on the server earlier. It becomes a
 * row like any other, so that there is one place to change it. */
export function handRows(work: Work, segments: { kind: string; startMs: number; endMs: number; action?: string; label?: string; source?: string }[]): SkipRow[] {
  return segments
    .filter((s) => s.source === 'manual' && SKIP_KINDS.includes(s.kind) && !work.skips.some((r) => r.kind === s.kind))
    .map((s) => ({
      key: newKey(), kind: s.kind, start: s.startMs / 1000, end: s.endMs > s.startMs ? s.endMs / 1000 : null,
      action: s.action === 'auto' || s.action === 'mark' || s.action === 'button' ? s.action : usualAction(s.kind), label: s.label ?? '',
    }))
}

/** Every id anywhere in a file: a new one must not be any of them. */
function idsIn(v: unknown, out: Set<string>): Set<string> {
  if (Array.isArray(v)) v.forEach((x) => idsIn(x, out))
  else if (v && typeof v === 'object') for (const [k, x] of Object.entries(v)) { if (k === 'id' && typeof x === 'string') out.add(x); else idsIn(x, out) }
  return out
}

/** A row's time in place of the file's: the file's own way of writing it stays while it says the same moment. */
function put(e: Entry, name: 'start' | 'end', value: number | null) {
  if (value === null) { delete e[name]; return }
  if (timeOf(e[name]) !== value) e[name] = round(value)
}

const optional = (e: Entry, name: string, value: string | number) => { if (value) e[name] = value; else delete e[name] }

/** An entry whose times a person moved is no longer what its origin said it was. */
function moved(raw: Entry | undefined, e: Entry) {
  if (raw && (timeOf(raw.start) !== timeOf(e.start) || timeOf(raw.end) !== timeOf(e.end))) delete e.origin
}

export type Sections = { skips?: boolean; scenes?: boolean; marks?: boolean }

/** The file with the changed sections written into it. A section not named, and everything this editor does not show
 * (other kinds, other cuts, hidden scenes, every other field), stays as it was. */
export function write(fresh: Entry | undefined, work: Work, sections: Sections, version: number): Entry {
  const out: Entry = { format: 'wittyinfo', version, ...fresh }
  const taken = idsIn(out, new Set())
  let n = 0
  const free = (stem: string) => { let id = ''; do id = `${stem}${++n}`; while (taken.has(id)); taken.add(id); return id }
  const set = (name: string, ours: (m: Entry, e: Entry) => boolean, rows: Entry[]) => {
    const all = [...list(out[name]).filter((e) => !ours(out, e)), ...rows]
    if (all.length) out[name] = all; else delete out[name]
  }
  if (sections.skips) {
    set('segments', isSkip, byStart(work.skips).map((r) => {
      const e: Entry = { id: undefined, ...r.raw, type: r.kind }
      if (typeof e.id !== 'string') e.id = free('s')
      put(e, 'start', r.start)
      put(e, 'end', r.end)
      optional(e, 'label', r.label.trim())
      if (r.action !== usualAction(r.kind) || r.raw?.action !== undefined) e.action = r.action; else delete e.action
      moved(r.raw, e)
      return e
    }))
    const kept = Array.isArray(out.absent) ? out.absent.filter((k) => !ABSENT_KINDS.includes(k as string)) : []
    const absent = [...kept, ...work.absent.filter((k) => !work.skips.some((r) => r.kind === k))]
    if (absent.length) out.absent = absent; else delete out.absent
  }
  if (sections.scenes) {
    set('chapters', isScene, byStart(work.scenes).map((r) => {
      const e: Entry = { id: undefined, ...r.raw, title: r.title.trim() }
      if (typeof e.id !== 'string') e.id = free('c')
      put(e, 'start', r.start)
      // An end or a picture's moment that no longer lies after the start would be wrong.
      const end = timeOf(e.end)
      if (end !== null && end <= r.start) delete e.end
      if (r.raw && timeOf(r.raw.start) !== r.start) { delete e.thumbnailAt; delete e.origin }
      return e
    }))
  }
  if (sections.marks) {
    set('filters', isMark, byStart(work.marks).map((r) => {
      const e: Entry = { id: undefined, ...r.raw, category: r.category }
      if (typeof e.id !== 'string') e.id = free('f')
      put(e, 'start', r.start)
      put(e, 'end', r.end)
      optional(e, 'level', r.level)
      optional(e, 'action', r.action)
      optional(e, 'label', r.label.trim())
      moved(r.raw, e)
      return e
    }))
  }
  return out
}

const plain = (rows: object[]) => JSON.stringify(rows.map((r) => ({ ...r, key: 0, raw: 0 })))

/** Which sections differ from what is saved. */
export function changed(saved: Work, now: Work): Required<Sections> {
  return {
    skips: plain(byStart(saved.skips)) !== plain(byStart(now.skips)) || [...saved.absent].sort().join() !== [...now.absent].sort().join(),
    scenes: plain(byStart(saved.scenes)) !== plain(byStart(now.scenes)),
    marks: plain(byStart(saved.marks)) !== plain(byStart(now.marks)),
  }
}
export const anyChanged = (s: Sections) => !!(s.skips || s.scenes || s.marks)

export type Problem = { key: number; lane: Lane; what: 'order' | 'past' | 'name' }

/** What stops a save. duration 0: not known. */
export function problems(work: Work, duration: number): Problem[] {
  const out: Problem[] = []
  const look = (lane: Lane, key: number, start: number, end: number | null) => {
    if (duration > 0 && start >= duration) out.push({ key, lane, what: 'past' })
    else if (end !== null && end <= start) out.push({ key, lane, what: 'order' })
  }
  work.skips.forEach((r) => look('skips', r.key, r.start, r.end))
  work.marks.forEach((r) => look('marks', r.key, r.start, r.end))
  for (const r of work.scenes) {
    look('scenes', r.key, r.start, null)
    if (!r.title.trim()) out.push({ key: r.key, lane: 'scenes', what: 'name' })
  }
  return out
}

/** Kinds there is more than one of though only one counts. */
export const twice = (skips: SkipRow[]): string[] => ONE_OF.filter((k) => skips.filter((r) => r.kind === k).length > 1)

export type Grip = 'start' | 'end' | 'move'

const within = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v))

/**
 * A part with one of its grips put at a time: an end stretches it, 'move' carries it whole, its length kept. An end of
 * null runs to the end of the video, and an end taken there becomes null. duration 0: not known.
 */
export function placed<T extends { start: number; end?: number | null }>(row: T, grip: Grip, to: number, duration: number): T {
  const last = duration > 0 ? duration : 86400
  const open = 'end' in row && row.end === null
  const end = row.end ?? (open ? last : null)
  if (grip === 'move') {
    if (end === null) return { ...row, start: round(within(to, 0, last - SHORTEST)) }
    const length = end - row.start
    const start = round(within(to, 0, Math.max(0, last - length)))
    return { ...row, start, end: open ? null : round(start + length) }
  }
  if (grip === 'start') return { ...row, start: round(within(to, 0, (end ?? last) - SHORTEST)) }
  const stop = round(within(to, row.start + SHORTEST, last))
  // Only a skip may be left to run to the end.
  const runs = 'action' in row && 'kind' in row && duration > 0 && stop >= duration - 0.05
  return { ...row, end: runs ? null : stop }
}

/** Where a key takes a grip from, or null for a key that is not one of the timeline's. frame: seconds, 0 if not known. */
export function stepFor(key: string, shift: boolean, frame: number): number | 'first' | 'last' | null {
  const by = shift ? 10 : 1
  switch (key) {
    case 'ArrowLeft': case 'ArrowDown': return -by
    case 'ArrowRight': case 'ArrowUp': return by
    case 'PageDown': return -10
    case 'PageUp': return 10
    case 'Home': return 'first'
    case 'End': return 'last'
    case ',': return frame > 0 ? -frame : null
    case '.': return frame > 0 ? frame : null
    default: return null
  }
}

/** The stretch of the video the bar shows: all of it, or `span` seconds around a moment. */
export function view(duration: number, span: number, middle: number): [number, number] {
  if (!(span > 0) || span >= duration) return [0, duration]
  const from = within(middle - span / 2, 0, duration - span)
  return [from, from + span]
}

/** How long a new skip is. */
export const usualLength = (kind: string): number => (kind === 'intro' || kind === 'recap' ? 60 : kind === 'commercial' ? 120 : kind === 'preview' ? 30 : 90)

/** A new skip at a moment; the end stays inside the video. */
export function newSkip(kind: string, at: number, duration: number): SkipRow {
  const start = round(within(at, 0, duration > 0 ? Math.max(0, duration - 1) : 86400))
  const end = start + usualLength(kind)
  return { key: newKey(), kind, start, end: kind === 'credits' || (duration > 0 && end >= duration) ? null : round(end), action: usualAction(kind), label: '' }
}

/** One frame's length from the moments of frames the browser drew; 0 while it cannot be told. */
export function frameOf(moments: number[]): number {
  const gaps = moments.slice(1).map((m, i) => m - moments[i]).filter((g) => g > 1 / 130 && g < 1 / 9).sort((a, b) => a - b)
  return gaps.length >= 5 ? gaps[Math.floor(gaps.length / 2)] : 0
}

export type History<T> = { past: T[]; tag: string; at: number }
export const noHistory = <T,>(): History<T> => ({ past: [], tag: '', at: 0 })

/** Keeps what was there before a change. Changes of one tag close together (typing a name, one drag) are one step. */
export function keep<T>(h: History<T>, before: T, tag: string, now: number): History<T> {
  if (tag && tag === h.tag && now - h.at < 1500) return { ...h, at: now }
  return { past: [...h.past.slice(-99), before], tag, at: now }
}

export function back<T>(h: History<T>): { history: History<T>; to: T | undefined } {
  return { history: { past: h.past.slice(0, -1), tag: '', at: 0 }, to: h.past[h.past.length - 1] }
}
