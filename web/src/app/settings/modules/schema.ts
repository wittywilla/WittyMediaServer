// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// A module's settings form, worked out from what getModuleSettings answers: the schema of one scope's settings and the
// pages they are on. Nothing here draws or asks, so node tests load it.

type Json = Record<string, unknown>

export type Control = 'switch' | 'choice' | 'number' | 'text' | 'secret' | 'list'
export type Setting = {
  key: string
  title: string
  about: string
  control: Control
  options: { value: string | number; label: string }[]
  min?: number
  max?: number
  length?: number
  whole: boolean
}
export type Group = { title: string; rows: Setting[] }
export type SettingsPage = { id: string; title: string; notes: { label: string; text: string }[]; groups: Group[] }

const record = (v: unknown): Json => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Json) : {})
const text = (v: unknown) => (typeof v === 'string' ? v : '')
const number = (v: unknown) => (typeof v === 'number' ? v : undefined)

/** A choice its module gave no name, as words: "noShuffle" is "No shuffle". One with no value at all stays empty. */
const inWords = (v: string | number) => {
  const words = String(v).replace(/([a-z])([A-Z])(?=[a-z])/g, (_, a: string, b: string) => a + ' ' + b.toLowerCase()).replace(/([a-z])([A-Z])/g, '$1 $2').replace(/[_-]+(?=\p{L})/gu, ' ')
  return words.slice(0, 1).toUpperCase() + words.slice(1)
}

function choicesOf(p: Json): Setting['options'] {
  if (Array.isArray(p.oneOf)) {
    const all = p.oneOf.map(record).filter((o) => typeof o.const === 'string' || typeof o.const === 'number')
    return all.map((o) => ({ value: o.const as string | number, label: text(o.title) || inWords(o.const as string | number) }))
  }
  if (Array.isArray(p.enum)) return p.enum.filter((v): v is string | number => typeof v === 'string' || typeof v === 'number').map((value) => ({ value, label: inWords(value) }))
  return []
}

/** The control for one property, or none for a shape the form can't hold. */
function setting(key: string, raw: unknown): Setting | undefined {
  const p = record(raw)
  const options = choicesOf(p)
  const control: Control | undefined = p['x-witty-secret'] === true ? 'secret' : options.length ? 'choice' : p.type === 'boolean' ? 'switch'
    : p.type === 'integer' || p.type === 'number' ? 'number' : p.type === 'string' ? 'text'
    : p.type === 'array' && record(p.items).type === 'string' ? 'list' : undefined
  if (!control) return undefined
  return { key, title: text(p.title) || key, about: text(p.description), control, options, min: number(p.minimum), max: number(p.maximum), length: number(p.maxLength), whole: p.type === 'integer' }
}

/** The pages of the form. A setting that names no page, or one that isn't there, is on the first; without pages there is one. */
export function formOf(page: unknown): SettingsPage[] {
  const whole = record(page)
  const declared = (Array.isArray(whole.pages) ? whole.pages : []).map(record)
  const pages: SettingsPage[] = (declared.length ? declared : [{ id: '' } as Json]).map((d) => ({
    id: text(d.id), title: text(d.title), groups: [],
    notes: (Array.isArray(d.notes) ? d.notes : []).map(record).map((n) => ({ label: text(n.label), text: text(n.text) })),
  }))
  for (const [key, raw] of Object.entries(record(record(whole.schema).properties))) {
    const row = setting(key, raw)
    if (!row) continue
    const on = pages.find((p) => p.id === record(raw)['x-witty-page']) ?? pages[0]
    const title = text(record(raw)['x-witty-group'])
    let group = on.groups.find((g) => g.title === title)
    if (!group) on.groups.push(group = { title, rows: [] })
    group.rows.push(row)
  }
  return pages.filter((p) => p.groups.length)
}

/** What a field holds while it is edited: text for everything but a switch. */
export type Draft = Record<string, string | boolean>

export function draftOf(pages: SettingsPage[], values: Json): Draft {
  const out: Draft = {}
  for (const row of pages.flatMap((p) => p.groups.flatMap((g) => g.rows))) {
    const v = values[row.key]
    out[row.key] = row.control === 'switch' ? v === true : row.control === 'secret' ? ''
      : row.control === 'list' ? (Array.isArray(v) ? v.join('\n') : '') : v === undefined || v === null ? '' : String(v)
  }
  return out
}

/**
 * The values to send: only what was changed. An emptied number goes back to its default (null), and a secret left empty
 * stays as it is; taking one away is asked for by name in `clear`.
 */
export function changesOf(pages: SettingsPage[], was: Draft, now: Draft, clear: string[] = []): Json {
  const out: Json = {}
  for (const row of pages.flatMap((p) => p.groups.flatMap((g) => g.rows))) {
    const v = now[row.key]
    if (clear.includes(row.key)) { out[row.key] = null; continue }
    if (v === was[row.key]) continue
    if (row.control === 'switch') out[row.key] = v
    else if (row.control === 'secret') { if (v) out[row.key] = v }
    else if (row.control === 'number') out[row.key] = String(v).trim() === '' || !Number.isFinite(Number(v)) ? null : Number(v)
    else if (row.control === 'choice') out[row.key] = row.options.find((o) => String(o.value) === v)?.value ?? null
    else if (row.control === 'list') out[row.key] = String(v).split('\n').map((x) => x.trim()).filter(Boolean)
    else out[row.key] = v
  }
  return out
}
