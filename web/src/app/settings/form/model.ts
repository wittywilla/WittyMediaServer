// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The settings form's rules, with nothing drawn: what a field reads and writes, what counts as a change, what is wrong
// with what was typed, and the one change that is sent.

import type { ReactNode } from 'react'
import { LIMITS, type Settings, type SettingsChange } from '../../api/client.generated.ts'

/** Where a setting lives: on its own, under playback, or among the named values. */
export type Target = 'top' | 'playback' | 'values'
/** Another field's value as the person sees it now. */
export type Get = (id: string) => unknown

type Base = {
  /** The element's id, so that a search can link to #id. */
  id: string
  /** The setting's name in the contract. */
  name: string
  /** 'top' when left out. */
  in?: Target
  title: () => string
  desc?: () => string
  /** Something to know before filling it in, as the server says it: shown above the row. */
  note?: (saved: Settings) => string | undefined
  showIf?: (get: Get) => boolean
  disabledIf?: (get: Get) => boolean
  /** Drawn under the row, such as a test button. */
  extra?: (get: Get) => ReactNode
}
export type Choice = { value: string; label: string }
export type FieldSpec = Base & (
  | { kind: 'switch' }
  /** numeric: the setting is a number, and the choices are its values. */
  | { kind: 'choice'; options: (get: Get) => Choice[]; numeric?: boolean; segmented?: boolean }
  /** A whole number. scale: how many stored steps one shown step is. zeroOr: 0 is allowed (no limit), else at least this. */
  | { kind: 'number'; unit?: () => string; min?: number; max?: number; scale?: number; zeroOr?: number; zeroMeans?: () => string }
  | { kind: 'text'; maxLength?: number; placeholder?: string; mono?: boolean }
  /** Never shown: only whether one is saved (setName, a yes or no beside it; among values, secretsSet). */
  | { kind: 'secret'; setName?: string; maxLength?: number }
  /** A list, one to a line. */
  | { kind: 'lines'; maxItems?: number; maxLength?: number }
  /** A control of its own. */
  | { kind: 'custom'; render: (p: { value: unknown; set: (v: unknown) => void; get: Get; disabled: boolean }) => ReactNode }
  /** Words only: nothing is read or written. */
  | { kind: 'info'; show: () => ReactNode }
)

export type SectionSpec = {
  id: string
  title?: () => string
  desc?: () => string
  fields: FieldSpec[]
  /** Behind a disclosure. */
  more?: FieldSpec[]
  moreTitle?: () => string
}
export type Draft = Record<string, unknown>

export const fieldsOf = (sections: SectionSpec[]): FieldSpec[] => sections.flatMap((s) => [...s.fields, ...(s.more ?? [])])

/** The part of a request the server names when it refuses this field. */
export const pathOf = (f: FieldSpec): string => (f.in && f.in !== 'top' ? `/${f.in}/${f.name}` : '/' + f.name)

export function fieldAt(fields: FieldSpec[], path: string | undefined): FieldSpec | undefined {
  if (!path) return undefined
  return fields.find((f) => path === pathOf(f) || path.startsWith(pathOf(f) + '/'))
}

const bag = (f: FieldSpec, s: Settings): Record<string, unknown> => {
  const at = f.in ?? 'top'
  return (at === 'top' ? s : s[at]) as unknown as Record<string, unknown>
}

/** Whether this server has the setting at all: a named value it doesn't list isn't offered. */
export function present(f: FieldSpec, s: Settings): boolean {
  if (f.kind === 'info' || f.kind === 'secret') return true
  return f.in !== 'values' || Object.hasOwn(s.values, f.name)
}

/** What is saved. For a secret, only whether there is one. */
export function savedOf(f: FieldSpec, s: Settings): unknown {
  if (f.kind === 'info') return undefined
  if (f.kind === 'secret') return f.in === 'values' ? s.secretsSet.includes(f.name) : !!(s as unknown as Record<string, unknown>)[f.setName ?? f.name + 'Set']
  return bag(f, s)[f.name]
}

export const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b)

/** A number field is edited as its text. */
export const numberText = (f: FieldSpec, stored: unknown): string => (typeof stored === 'number' ? String(stored / (f.kind === 'number' ? f.scale ?? 1 : 1)) : '')

/** Whether an edit still differs from what is saved. */
export function changed(f: FieldSpec, saved: unknown, edit: unknown): boolean {
  if (edit === undefined) return false
  // A secret: text is a new one, empty takes a saved one away.
  if (f.kind === 'secret') return edit !== '' || saved === true
  if (f.kind === 'number') return edit !== numberText(f, saved)
  if (f.kind === 'choice' && f.numeric) return edit !== String(saved)
  return !same(saved, edit)
}

type Bounds = { minimum?: number; maximum?: number; maxLength?: number; maxItems?: number }

/** The contract's limits for a field, where it has any, with the field's own over them. */
export function limitsOf(f: FieldSpec): Bounds {
  const table = f.in === 'playback' ? LIMITS.PlaybackSettingsChange : f.in === 'values' ? {} : LIMITS.SettingsChange
  const own: Bounds = { ...(table as Record<string, Bounds>)[f.name] }
  if (f.kind === 'number') {
    if (f.min !== undefined) own.minimum = f.min
    if (f.max !== undefined) own.maximum = f.max
  }
  if ((f.kind === 'text' || f.kind === 'secret' || f.kind === 'lines') && f.maxLength !== undefined) own.maxLength = f.maxLength
  if (f.kind === 'lines' && f.maxItems !== undefined) own.maxItems = f.maxItems
  return own
}

export type Problem =
  | { code: 'number' }
  | { code: 'range'; min: number; max: number }
  | { code: 'zeroOr'; min: number; max: number }
  | { code: 'long'; max: number }
  | { code: 'many'; max: number }

/** What is wrong with an edit, before the server is asked. */
export function problemWith(f: FieldSpec, edit: unknown): Problem | undefined {
  const l = limitsOf(f)
  if (f.kind === 'number') {
    const scale = f.scale ?? 1
    const stored = typeof edit === 'string' && edit.trim() ? Number(edit) * scale : NaN
    if (!Number.isFinite(stored) || Math.abs(stored - Math.round(stored)) > 1e-6) return { code: 'number' }
    const n = Math.round(stored)
    const min = (l.minimum ?? Number.MIN_SAFE_INTEGER) / scale
    const max = (l.maximum ?? Number.MAX_SAFE_INTEGER) / scale
    if (f.zeroOr !== undefined && n !== 0 && (n < f.zeroOr || n > (l.maximum ?? n))) return { code: 'zeroOr', min: f.zeroOr / scale, max }
    if (n / scale < min || n / scale > max) return { code: 'range', min, max }
  }
  if (typeof edit === 'string' && l.maxLength !== undefined && f.kind !== 'number' && edit.length > l.maxLength) return { code: 'long', max: l.maxLength }
  if (f.kind === 'lines' && Array.isArray(edit)) {
    if (l.maxItems !== undefined && edit.length > l.maxItems) return { code: 'many', max: l.maxItems }
    if (l.maxLength !== undefined && edit.some((x) => String(x).length > l.maxLength!)) return { code: 'long', max: l.maxLength }
  }
  return undefined
}

/** What is sent: the changed settings only. */
export function changeOf(fields: FieldSpec[], saved: Settings, draft: Draft): SettingsChange {
  const out: Record<string, unknown> = {}
  for (const f of fields) {
    const edit = draft[f.id]
    if (f.kind === 'info' || !changed(f, savedOf(f, saved), edit)) continue
    let value = edit
    if (f.kind === 'number') value = Math.round(Number(edit) * (f.scale ?? 1))
    else if (f.kind === 'choice' && f.numeric) value = Number(edit)
    else if (f.kind === 'lines') value = (edit as string[]).map((x) => x.trim()).filter(Boolean)
    else if ((f.kind === 'text' || f.kind === 'secret') && typeof edit === 'string') value = edit.trim()
    const at = f.in ?? 'top'
    if (at === 'top') out[f.name] = value
    else {
      const inner = (out[at] ??= {}) as Record<string, unknown>
      inner[f.name] = value
    }
  }
  return out as SettingsChange
}
