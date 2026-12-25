// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The plain sums of the music editor (musicRules.test.mjs): what Save sends, what is wrong with a field as typed, and
// where an album or artist is once it has another name. No drawing and no calls.

import type { FieldValue, MusicEdit, MusicEdited, MusicField } from '../api/client.generated'

export type MusicKind = 'song' | 'album' | 'artist'
/** The kinds a page's header has, by the editor's word for them. */
export const musicKindOf = (header: string): MusicKind | null => (header === 'track' ? 'song' : header === 'album' || header === 'artist' ? header : null)

/** The most songs one change may name, as the server has it. */
export const MOST_SONGS = 500

export type Draft = {
  /** What was typed, by field. */
  typed: Record<string, string>
  /** Fields of songs that differ which are to be emptied on all of them. */
  emptied: string[]
  /** Fields to put back to what the files say. */
  back: string[]
  /** A picture chosen; '' for none. */
  picture: string
}
export const EMPTY: Draft = { typed: {}, emptied: [], back: [], picture: '' }

/** A field as the form shows it. Where songs differ, a box that was typed in and emptied again is as it was: Mixed. */
export function shown(f: MusicField, d: Draft): { value: string; mixed: boolean; changed: boolean } {
  if (d.back.includes(f.name)) return { value: f.original ?? '', mixed: f.original === undefined, changed: true }
  if (d.emptied.includes(f.name)) return { value: '', mixed: false, changed: true }
  const typed = d.typed[f.name]
  if (typed === undefined || (f.mixed ? !typed.trim() : typed === f.value)) return { value: typed ?? f.value, mixed: f.mixed, changed: false }
  return { value: typed, mixed: false, changed: true }
}

/** What Save sends: only what changed. */
export function musicEdit(ids: string[], fields: MusicField[], d: Draft): MusicEdit {
  const set: FieldValue[] = [], revert: string[] = []
  for (const f of fields) {
    if (d.back.includes(f.name)) { revert.push(f.name); continue }
    const now = shown(f, d)
    if (now.changed) set.push({ name: f.name, value: now.value.trim() })
  }
  if (d.back.includes('picture')) revert.push('picture')
  else if (d.picture) set.push({ name: 'picture', value: d.picture })
  return { ids, ...(set.length ? { set } : {}), ...(revert.length ? { revert } : {}) }
}
export const nothingToSave = (e: MusicEdit): boolean => !e.set?.length && !e.revert?.length

/** Typing in a field takes back that it was to be emptied or put back. */
export const typeIn = (d: Draft, name: string, value: string): Draft =>
  ({ ...d, typed: { ...d.typed, [name]: value }, emptied: d.emptied.filter((n) => n !== name), back: d.back.filter((n) => n !== name) })
/** A field as it was when the editor opened. */
export function leaveAlone(d: Draft, name: string): Draft {
  const { [name]: _, ...typed } = d.typed
  return { ...d, typed, emptied: d.emptied.filter((n) => n !== name), back: d.back.filter((n) => n !== name) }
}
export const empty = (d: Draft, name: string): Draft => ({ ...leaveAlone(d, name), emptied: [...d.emptied.filter((n) => n !== name), name] })
export const putBack = (d: Draft, name: string): Draft => ({ ...leaveAlone(d, name), ...(name === 'picture' ? { picture: '' } : {}), back: [...d.back.filter((n) => n !== name), name] })

/** What is wrong with a field as typed: a code the dialog words, or nothing. */
export function musicProblem(name: string, value: string): 'name' | 'year' | 'number' | null {
  const v = value.trim()
  if (name === 'title') return v ? null : 'name'
  if (!v) return null
  if (name === 'year') return /^[12]\d{3}$/.test(v) ? null : 'year'
  if (name === 'track' || name === 'disc') return /^\d{1,4}$/.test(v) ? null : 'number'
  return null
}

/** The page of an album or artist, by its names. */
export function musicAddress(kind: 'album' | 'artist', at: Pick<MusicEdited, 'libraryId' | 'artist' | 'album'>): string {
  const q = new URLSearchParams(kind === 'album' ? { artist: at.artist, album: at.album } : { name: at.artist })
  return '/' + kind + '/' + encodeURIComponent(at.libraryId) + '?' + q.toString()
}

/** The new address of the page someone is on, once what it shows has another name; null when it is still there. */
export function movedTo(kind: MusicKind, at: MusicEdited, here: { pathname: string; search: string }): string | null {
  if (kind === 'song' || !here.pathname.startsWith('/' + kind + '/')) return null
  const q = new URLSearchParams(here.search)
  const same = kind === 'album' ? q.get('album') === at.album && q.get('artist') === at.artist : q.get('name') === at.artist
  return same ? null : musicAddress(kind, at)
}
