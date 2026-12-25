// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Who may edit, share, save and delete, and the plain sums the edit dialogs do (rules.test.mjs). No drawing and no
// calls. Every "may" fails closed: anything not known to be allowed is not.

import type { Account, ArtKind, FieldValue, MyLimits, TitleEdit, TitleField } from '../api/client.generated'

type Who = Pick<Account, 'role'> | null | undefined

/** Editing titles, libraries, pictures and matches, and taking a title out of its library: administrators only. */
export const mayManage = (me: Who): boolean => me?.role === 'admin'

/** A link for someone without an account: an adult or administrator, links turned on, and the profile may share. */
export const mayShare = (me: Who, linksOn: boolean | undefined, limits: MyLimits | null | undefined): boolean =>
  (me?.role === 'admin' || me?.role === 'adult') && linksOn === true && limits?.features?.sharing === true

/** A new collection: adults and administrators. */
export const mayMakeCollection = (me: Who): boolean => me?.role === 'admin' || me?.role === 'adult'

/** Putting a title on a list of one's own (Watch later included): anyone with an account but a guest. */
export const maySave = (me: Who): boolean => me?.role === 'admin' || me?.role === 'adult' || me?.role === 'kids'

/** Changing or deleting a collection: its owner or an administrator; never a child or guest; Watch later is never deleted. */
export const mayDeleteCollection = (me: Who, c: { mine: boolean; system?: string }): boolean =>
  !c.system && mayMakeCollection(me) && (c.mine === true || me?.role === 'admin')

/** Home videos, and the clips of a photo library: their editor is "Chapters" alone. The server files them as films
 * (or videos), so it is the library that says. */
export const isHomeVideo = (libraryKind: string | undefined): boolean => libraryKind === 'videos' || libraryKind === 'photos'

export type Target = 'item' | 'show'

/** What an id says by itself: "show-5" is show 5. Nothing when the title has to be asked what it is. */
export const prefixedShow = (itemId: string): string | null => /^show-(.+)$/.exec(itemId)?.[1] ?? null

/**
 * Whether the title editor offers the film or series choice: to an administrator, for a film or a series (an episode is
 * part of one, which the server refuses), and only where the app has the server's route for it (titleKind.ts).
 */
export const mayChooseKind = (me: Who, kind: string, offered: boolean): boolean => offered && mayManage(me) && (kind === 'movie' || kind === 'show')

/** A title's address by what it is filed as. */
export const titleAddress = (target: string, id: string): string => (target === 'show' ? '/show/' : '/item/') + encodeURIComponent(id)

export const ART_KINDS: ArtKind[] = ['poster', 'backdrop', 'banner', 'logo']
export const isArtField = (name: string): boolean => (ART_KINDS as string[]).includes(name)
/** Lists, which the editor gives joined with |. */
export const isListField = (name: string): boolean => ['genres', 'tags', 'studios', 'edition'].includes(name)
export const isTimeField = (name: string): boolean => name === 'introStart' || name === 'introEnd'
export const isNumberField = (name: string): boolean => ['year', 'rating', 'season', 'episode', 'episodeEnd'].includes(name)

export const listOf = (value: string): string[] => value.split('|').map((s) => s.trim()).filter(Boolean)
export const joinOf = (list: string[]): string => list.join('|')
/** More typed into a list: commas and | separate, and what is there already (in any case) isn't added twice. */
export function addedTo(list: string[], typed: string): string[] {
  const out = [...list]
  for (const p of typed.split(/[,|]/).map((s) => s.trim()).filter(Boolean)) if (!out.some((x) => x.toLowerCase() === p.toLowerCase())) out.push(p)
  return out
}

/** Seconds as 1:05 or 1:02:05, with the fraction kept when there is one. */
export function clock(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return ''
  const whole = Math.floor(seconds)
  const h = Math.floor(whole / 3600), m = Math.floor((whole % 3600) / 60), s = whole % 60
  const frac = Math.round((seconds - whole) * 100) / 100
  const ss = String(s).padStart(2, '0') + (frac ? String(frac).slice(1) : '')
  return h ? h + ':' + String(m).padStart(2, '0') + ':' + ss : m + ':' + ss
}
/** A typed time (65, 1:05, 1:02:05) as seconds; null for empty; NaN for anything else, or more than a day. */
export function secondsOf(typed: string): number | null {
  const s = typed.trim()
  if (!s) return null
  if (!/^(\d+(\.\d+)?|(\d+:){1,2}\d{1,2}(\.\d+)?)$/.test(s)) return NaN
  const parts = s.split(':').map(Number)
  if (parts.length > 1 && parts.slice(1).some((p) => p >= 60)) return NaN
  const total = parts.reduce((a, p) => a * 60 + p, 0)
  return total <= 86400 ? total : NaN
}

/** What is wrong with a field as typed: a code the dialog words, or nothing. */
export function problemOf(name: string, value: string): 'year' | 'rating' | 'number' | 'time' | 'title' | null {
  const v = value.trim()
  if (name === 'title') return v ? null : 'title'
  if (!v) return null
  if (name === 'year') return /^\d{4}$/.test(v) ? null : 'year'
  if (name === 'rating') { const n = Number(v); return n >= 0 && n <= 10 ? null : 'rating' }
  if (isNumberField(name)) return /^\d+$/.test(v) ? null : 'number'
  if (isTimeField(name)) return Number.isFinite(Number(v)) && Number(v) >= 0 ? null : 'time'
  return null
}

/** Whether a field is locked once saved: what was chosen with its button, else its lock, and a changed field is locked. */
export const lockedAfter = (field: TitleField, value: string | undefined, chosen: boolean | undefined): boolean =>
  chosen ?? (field.locked || (value !== undefined && value !== field.value))

/** What Save asks the server: the changed values, and the locks that were set or lifted by hand. */
export function titleEdit(fields: TitleField[], draft: Record<string, string>, locks: Record<string, boolean>): TitleEdit {
  const values: FieldValue[] = fields.filter((f) => f.name in draft && draft[f.name] !== f.value).map((f) => ({ name: f.name, value: draft[f.name] }))
  const lock = Object.keys(locks).filter((n) => locks[n])
  const unlock = Object.keys(locks).filter((n) => !locks[n])
  return { ...(values.length ? { fields: values } : {}), ...(lock.length ? { lock } : {}), ...(unlock.length ? { unlock } : {}) }
}
export const nothingIn = (e: TitleEdit): boolean => !e.fields?.length && !e.lock?.length && !e.unlock?.length
