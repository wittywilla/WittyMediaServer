// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The one place that writes dates, times, numbers and sizes. The words are the app's language; the order of a date, the
// clock, the first day of the week, the number marks and the time zone are the device's ("Match this device", the
// default) or the person's own choices. Nothing here touches the page, so node tests load it.

export type DateStyle = '' | 'short' | 'medium' | 'long' | 'iso'
export type Numbers = '' | 'point' | 'comma' | 'space'
/** What a person chose. An empty value is "as the region writes it". Ignored while match is on. */
export type RegionChoice = {
  match: boolean
  region: string
  date: DateStyle
  hours: '' | '12' | '24'
  /** 1 is Monday … 7 is Sunday; 0 is the region's. */
  weekStart: number
  numbers: Numbers
  size: '' | 'decimal' | 'binary'
  timeZone: string
}
export const MATCH: RegionChoice = { match: true, region: '', date: '', hours: '', weekStart: 0, numbers: '', size: '', timeZone: '' }

const one = <T>(v: unknown, of: readonly T[], else_: T): T => (of.includes(v as T) ? (v as T) : else_)
/** A choice as it was kept, anything unknown in it left out. */
export function readChoice(v: unknown): RegionChoice {
  const o = (v && typeof v === 'object' ? v : {}) as Record<string, unknown>
  return {
    match: o.match !== false,
    region: typeof o.region === 'string' && /^[A-Z]{2}$/.test(o.region) ? o.region : '',
    date: one<DateStyle>(o.date, ['short', 'medium', 'long', 'iso'], ''),
    hours: one<RegionChoice['hours']>(o.hours, ['12', '24'], ''),
    weekStart: one(o.weekStart, [1, 2, 3, 4, 5, 6, 7], 0),
    numbers: one<Numbers>(o.numbers, ['point', 'comma', 'space'], ''),
    size: one<RegionChoice['size']>(o.size, ['decimal', 'binary'], ''),
    timeZone: typeof o.timeZone === 'string' && o.timeZone.length <= 64 && zoneKnown(o.timeZone) ? o.timeZone : '',
  }
}

function zoneKnown(zone: string): boolean {
  if (!zone) return false
  try { new Intl.DateTimeFormat('en', { timeZone: zone }); return true } catch { return false }
}

export const MARKS: Record<Exclude<Numbers, ''>, { group: string; decimal: string }> = {
  point: { group: ',', decimal: '.' }, comma: { group: '.', decimal: ',' }, space: { group: '\u202f', decimal: ',' },
}
const DAYS = ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun']

/** What a device says of itself. */
export type DeviceRegion = { languages: readonly string[]; hour12: boolean; timeZone: string; decimal: string; group: string }

export function deviceRegion(): DeviceRegion {
  let hour12 = false, timeZone = '', decimal = '.', group = ','
  let languages: readonly string[] = []
  try {
    languages = typeof navigator === 'undefined' ? [] : navigator.languages?.length ? navigator.languages : [navigator.language]
    const clock = new Intl.DateTimeFormat(undefined, { hour: 'numeric' }).resolvedOptions().hourCycle
    hour12 = clock === 'h11' || clock === 'h12'
    timeZone = new Intl.DateTimeFormat().resolvedOptions().timeZone ?? ''
    const parts = new Intl.NumberFormat().formatToParts(1234567.5)
    decimal = parts.find((p) => p.type === 'decimal')?.value ?? decimal
    group = parts.find((p) => p.type === 'group')?.value ?? group
  } catch { /* an engine without Intl's details: the defaults */ }
  return { languages, hour12, timeZone, decimal, group }
}

/** The country in a locale tag, or the likeliest one for its language. */
export function regionOf(tag: string): string {
  try { const l = new Intl.Locale(tag); return l.region ?? l.maximize().region ?? '' } catch { return '' }
}

type WeekInfo = { firstDay?: number }
function firstDayOf(region: string): number {
  try {
    const l = new Intl.Locale(`und-${region || 'US'}`).maximize() as Intl.Locale & { getWeekInfo?: () => WeekInfo; weekInfo?: WeekInfo }
    return (l.getWeekInfo?.() ?? l.weekInfo)?.firstDay ?? 1
  } catch { return 1 }
}
function hour12Of(region: string): boolean {
  try {
    const clock = new Intl.DateTimeFormat(new Intl.Locale(`und-${region}`).maximize().toString(), { hour: 'numeric' }).resolvedOptions().hourCycle
    return clock === 'h11' || clock === 'h12'
  } catch { return false }
}
function marksOf(region: string): { group: string; decimal: string } {
  try {
    const parts = new Intl.NumberFormat(new Intl.Locale(`und-${region}`).maximize().toString()).formatToParts(1234567.5)
    return { group: parts.find((p) => p.type === 'group')?.value ?? ',', decimal: parts.find((p) => p.type === 'decimal')?.value ?? '.' }
  } catch { return MARKS.point }
}

export type Resolved = {
  /** The locale words and date order are asked for in. */
  locale: string
  region: string
  date: DateStyle
  hour12: boolean
  weekStart: number
  marks: { group: string; decimal: string }
  size: 'decimal' | 'binary'
  /** Only when it isn't the device's own. */
  timeZone?: string
  zoneName: string
}

export function resolve(choice: RegionChoice, language: string, device: DeviceRegion): Resolved {
  const app = language || 'en'
  const base = app.split('-')[0]
  const same = device.languages.find((l) => l.split('-')[0].toLowerCase() === base)
  const own = !choice.match && choice.region
  const region = own || regionOf(same ?? device.languages[0] ?? '') || regionOf(app) || 'US'
  // Portuguese keeps the way it is written (Brazil's or Portugal's), which its tag says.
  const tag = base === 'pt' && app.includes('-') ? app : `${base}-${region}`
  const c = choice.match ? MATCH : choice
  const hour12 = c.hours ? c.hours === '12' : own ? hour12Of(region) : device.hour12
  const weekStart = c.weekStart || firstDayOf(region)
  const marks = c.numbers ? MARKS[c.numbers] : own ? marksOf(region) : { group: device.group, decimal: device.decimal }
  const zone = c.timeZone && c.timeZone !== device.timeZone ? c.timeZone : ''
  return {
    locale: tag, region, date: c.date, hour12, weekStart, marks, size: c.size || 'decimal',
    ...(zone ? { timeZone: zone } : {}), zoneName: zone || device.timeZone,
  }
}

// ---------------------------------------------------------------- the choice in force

let choice = MATCH
let language = 'en'
let now: Resolved | null = null
const listeners = new Set<() => void>()
const changed = () => { now = null; numbers.clear(); listeners.forEach((f) => f()) }

export const regionChoice = () => choice
export function setRegionChoice(next: RegionChoice) { choice = next; changed() }
/** The app's language, which the words in a date are in (set by i18n). */
export function setFormatLanguage(code: string) { if (code !== language) { language = code; changed() } }
export function onRegion(f: () => void): () => void { listeners.add(f); return () => { listeners.delete(f) } }
export const region = (): Resolved => (now ??= resolve(choice, language, deviceRegion()))

// Years match the files' and the server's everywhere, whatever calendar a region has of its own.
const dateLocale = (r: Resolved) => `${r.locale}-u-ca-gregory-hc-${r.hour12 ? 'h12' : 'h23'}`

const dates = new Map<string, Intl.DateTimeFormat>()
function formatter(locale: string, opts: Intl.DateTimeFormatOptions): Intl.DateTimeFormat {
  const key = `${locale}|${JSON.stringify(opts)}`
  let f = dates.get(key)
  if (!f) {
    try { f = new Intl.DateTimeFormat(locale, opts) } catch { f = new Intl.DateTimeFormat('en', opts) }
    if (dates.size > 200) dates.clear()
    dates.set(key, f)
  }
  return f
}

const two = (n: number) => String(n).padStart(2, '0')
function iso(d: Date, timeZone?: string): string {
  const parts = formatter('en-u-ca-gregory', { year: 'numeric', month: '2-digit', day: '2-digit', ...(timeZone ? { timeZone } : {}) }).formatToParts(d)
  const of = (type: string) => parts.find((p) => p.type === type)?.value ?? ''
  return timeZone ? `${of('year')}-${of('month')}-${of('day')}` : `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`
}

function write(v: Date, opts: Intl.DateTimeFormatOptions, r: Resolved): string {
  const whole = opts.dateStyle && opts.dateStyle !== 'full'
  if (whole && r.date === 'iso') {
    const { dateStyle: _, timeStyle, ...rest } = opts
    return timeStyle ? `${iso(v, rest.timeZone)} ${formatter(dateLocale(r), { ...rest, timeStyle }).format(v)}` : iso(v, rest.timeZone)
  }
  // The chosen date style stands for an ordinary full date; a caller that asks for the short one keeps it short.
  const styled = r.date && r.date !== 'iso' && (opts.dateStyle === 'medium' || opts.dateStyle === 'long') ? { ...opts, dateStyle: r.date } : opts
  return formatter(dateLocale(r), styled).format(v)
}

const DAY_ONLY = /^(\d{4})-(\d{2})-(\d{2})$/

/** A moment's date and/or time, in the chosen time zone. A day written as 2026-12-25 is that day everywhere. */
export function date(d: Date | number | string, opts: Intl.DateTimeFormatOptions = { dateStyle: 'medium' }, r: Resolved = region()): string {
  const day = typeof d === 'string' ? DAY_ONLY.exec(d) : null
  if (day) return calendar(new Date(+day[1], +day[2] - 1, +day[3]), opts, r)
  const v = d instanceof Date ? d : new Date(d)
  if (Number.isNaN(v.getTime())) return ''
  return write(v, r.timeZone && !opts.timeZone ? { ...opts, timeZone: r.timeZone } : opts, r)
}

/** A day or an hour of the calendar, built from its parts (a month's name, a weekday's): no time zone moves it. */
export function calendar(d: Date, opts: Intl.DateTimeFormatOptions = { dateStyle: 'medium' }, r: Resolved = region()): string {
  return Number.isNaN(d.getTime()) ? '' : write(d, opts, r)
}

/** The time of day. */
export const clock = (d: Date | number | string, opts: Intl.DateTimeFormatOptions = {}, r?: Resolved) =>
  date(d, { hour: 'numeric', minute: '2-digit', ...opts }, r)

/** Whether two moments fall on the same day, where the chosen time zone is. */
export const sameDay = (a: Date, b: Date, r: Resolved = region()) => iso(a, r.timeZone) === iso(b, r.timeZone)

/** A weekday's name: 1 is Monday … 7 is Sunday. 1 January 2024 was a Monday. */
export const weekdayName = (day: number, weekday: 'long' | 'short' = 'long', r?: Resolved) => calendar(new Date(2024, 0, day), { weekday }, r)

/** The seven weekdays in the order the week is written here. */
export const weekOrder = (r: Resolved = region()): number[] => Array.from({ length: 7 }, (_, i) => ((r.weekStart - 1 + i) % 7) + 1)

const numbers = new Map<string, Intl.NumberFormat>()
/** A number: the words and digits of `locale` (the chosen region's when it's the app's language), the chosen marks. */
export function number(n: number, locale: string, opts?: Intl.NumberFormatOptions, r: Resolved = region()): string {
  const mine = locale.split('-')[0] === r.locale.split('-')[0]
  const tag = mine ? r.locale : locale
  const key = opts ? `${tag}|${JSON.stringify(opts)}` : tag
  let f = numbers.get(key)
  if (!f) {
    try { f = new Intl.NumberFormat(tag, opts) } catch { f = new Intl.NumberFormat('en', opts) }
    numbers.set(key, f)
  }
  if (!mine) return f.format(n)
  // Arabic digits have their own marks, which stay.
  return f.formatToParts(n).map((p) => (p.type === 'group' && p.value !== '٬' ? r.marks.group : p.type === 'decimal' && p.value !== '٫' ? r.marks.decimal : p.value)).join('')
}

/** A language's name in the app's language; a tag nobody names stays as it is. */
export function languageName(tag: string): string {
  try { return new Intl.DisplayNames([language], { type: 'language' }).of(tag) || tag } catch { return tag }
}

/** What a module's view is told as its locale: the language, with the region, first day and clock as Unicode extensions. */
export const viewLocale = (r: Resolved = region()) => `${r.locale}-u-fw-${DAYS[r.weekStart - 1]}-hc-${r.hour12 ? 'h12' : 'h23'}`

/** The headers that have the server write times as they read here. */
export function timeHeaders(): Record<string, string> {
  // The device is asked each time: it can be carried into another zone.
  const r = resolve(choice, language, deviceRegion())
  return { ...(r.zoneName ? { 'X-Witty-Time-Zone': r.zoneName } : {}), 'X-Witty-Clock': r.hour12 ? 'h12' : 'h24' }
}
