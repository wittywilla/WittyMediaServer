// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the Logs pages work out without the page: which tab an address means, what a filter asks the server, how new and
// older lines join what is shown. Nothing here draws or asks, so logs.test.mjs runs it as it is.
import type { Crash, LogAttr, LogEntry, LogHealth, LogModule, Module, SearchLogEntriesQuery } from '../../api/client.generated'

export const TABS = ['viewer', 'levels', 'modules', 'files', 'crashes', 'bundle'] as const
export type Tab = (typeof TABS)[number]

/** A session or module as the server names one: nothing odd, and not long. */
const PLAIN = /^[\w.:-]{1,100}$/
export const plainName = (text: string) => PLAIN.test(text)

/** The tab an address means. One that names a session or a module means the viewer, showing it. */
export function tabOf(params: URLSearchParams): Tab {
  if (params.get('session') || params.get('module') || params.get('request')) return 'viewer'
  return TABS.find((x) => x === params.get('tab')) ?? 'viewer'
}

/** The address of a tab, beside the page it is on. */
export const tabLink = (tab: Tab) => (tab === 'viewer' ? '/settings/logs' : `/settings/logs?tab=${tab}`)
export const crashLink = (id: string) => `${tabLink('crashes')}&crash=${encodeURIComponent(id)}`
export const moduleLink = (id: string) => `/settings/logs?module=${encodeURIComponent(id)}`

export type Filters = {
  level: string
  cats: string[]
  session: string
  /** The X-Request-Id of one request's answer. */
  request: string
  module: string
  kind: string
  text: string
  /** A moment as the browser's own field gives it (2026-01-31T18:30, this computer's time), or nothing. */
  until: string
}
export const NO_FILTERS: Filters = { level: '', cats: [], session: '', request: '', module: '', kind: '', text: '', until: '' }

const instant = (local: string): string | undefined => {
  const at = new Date(local)
  return local && !Number.isNaN(at.getTime()) ? at.toISOString() : undefined
}

/** The filters as the server's search takes them. Nothing chosen is left out, not sent empty. */
export function toQuery(f: Filters, more: SearchLogEntriesQuery = {}): SearchLogEntriesQuery {
  const query: SearchLogEntriesQuery = {}
  if (f.level) query.level = f.level
  if (f.cats.length) query.cat = f.cats.join(',')
  if (f.session) query.session = f.session
  if (f.request) query.request = f.request
  if (f.module) query.module = f.module
  // A session is one of its kind already.
  if (f.kind && !f.session && !f.request) query.kind = f.kind
  if (f.text.trim()) query.q = f.text.trim()
  const before = instant(f.until)
  // What is that old may only be in the files.
  if (before) { query.before = before; query.history = true }
  return { ...query, ...more }
}

/**
 * What to ask for the lines that came since. The session goes unasked: with one, the server reads its files, whose lines
 * have no numbers to come after; ofSession() picks them out here instead.
 */
export const newerQuery = (f: Filters, after: number, limit: number) => toQuery({ ...f, session: '', request: '', until: '' }, { after, limit })
export const ofSession = (entries: LogEntry[], session: string) => (session ? entries.filter((e) => e.session === session) : entries)
export const ofRequest = (entries: LogEntry[], request: string) => (request ? entries.filter((e) => e.request === request) : entries)

/**
 * The number to ask after next time: the last line that was given. Not the newest the server has, which may be a line
 * written after the search looked. When the answer came from files there is no number but that.
 */
export function lastSeen(entries: LogEntry[], newest: number, was: number, fromFiles: boolean): number {
  if (fromFiles) return newest
  return entries.reduce((n, e) => Math.max(n, e.seq), was)
}

export type Line = LogEntry & { key: number }
export const MOST = 1000

/** New lines on top of what is shown (newest first); the oldest make room. */
export const withNewer = (shown: Line[], added: Line[]): Line[] => [...added, ...shown].slice(0, MOST)
/** Older lines under what is shown. When there are too many the newest go, and `cut` says so. */
export function withOlder(shown: Line[], added: Line[]): { lines: Line[]; cut: boolean } {
  const all = [...shown, ...added]
  return { lines: all.slice(-MOST), cut: all.length > MOST }
}

/** The sessions among the lines, newest first. */
export const sessionsIn = (lines: LogEntry[], most = 12): string[] => [...new Set(lines.flatMap((l) => (l.session ? [l.session] : [])))].slice(0, most)

const LONG = ['stack', 'stderr', 'output']
/** A line's details: the short ones, and those that need a block of their own. Empty ones say nothing. */
export function details(attrs: LogAttr[]): { short: LogAttr[]; long: LogAttr[] } {
  const said = attrs.filter((a) => a.value !== '')
  const isLong = (a: LogAttr) => LONG.includes(a.key) || a.value.includes('\n') || a.value.length > 300
  return { short: said.filter((a) => !isLong(a)), long: said.filter(isLong) }
}
export const attr = (e: LogEntry, key: string): string => e.attrs.find((a) => a.key === key)?.value ?? ''

/** A line as text to copy, in English whatever the app's language, as the log files are. */
export const lineText = (e: LogEntry): string =>
  [e.time, e.level.toUpperCase(), e.cat, e.msg, e.module && `module=${e.module}`, e.session && `session=${e.session}`, ...e.attrs.map((a) => `${a.key}=${a.value}`)].filter(Boolean).join(' ')

/** What is wrong with the log itself, if anything. */
export const inTrouble = (h: LogHealth) => !!h.problem || h.dropped > 0 || h.lost > 0 || h.quieted > 0 || h.lowDisk

/** The newest crash nobody has looked at, and how many more there are. A report someone saved isn't a crash. */
export function unseen(crashes: Crash[]): { newest?: Crash; more: number } {
  const all = crashes.filter((c) => !c.seen && c.kind !== 'saved')
  return { newest: all[0], more: Math.max(0, all.length - 1) }
}

// A module nothing has been logged for has only its name and version: the rest is left out, not made up.
type Logged = Pick<LogModule, 'id' | 'level' | 'topics' | 'lines' | 'warnings' | 'errors'> & Partial<Pick<LogModule, 'new' | 'missing' | 'offers'>>
export type ModuleRow = Logged & { name: string; version: string; gone: boolean }
/**
 * Every installed module, with how it is logged, and those that are logged but no longer installed. `installed` is null
 * while it isn't known: then nothing is called gone.
 */
export function moduleRows(logged: LogModule[], installed: Module[] | null): ModuleRow[] {
  const left = new Map(logged.map((m) => [m.id.toLowerCase(), m]))
  const rows: ModuleRow[] = (installed ?? []).map((m) => {
    const own = left.get(m.id.toLowerCase())
    left.delete(m.id.toLowerCase())
    return { ...(own ?? { topics: [], lines: 0, warnings: 0, errors: 0 }), id: m.id, name: m.name || m.id, version: m.version, gone: false }
  })
  for (const m of left.values()) rows.push({ ...m, name: m.name || m.id, version: m.version, gone: m.missing || installed !== null })
  return rows.sort((a, b) => a.name.localeCompare(b.name))
}

/** Whole days, hours and minutes, from seconds. */
export function spanOf(seconds: number): { days: number; hours: number; minutes: number } {
  const minutes = Math.floor(seconds / 60)
  return { days: Math.floor(minutes / 1440), hours: Math.floor(minutes / 60) % 24, minutes: minutes % 60 }
}

/** Whether new log limits would keep less than now: that deletes files at once. */
export const keepsLess = (now: { maxSize?: number; keepDays?: number }, next: { maxSize: number; keepDays: number }) =>
  next.maxSize < (now.maxSize ?? Infinity) || next.keepDays < (now.keepDays ?? Infinity)
