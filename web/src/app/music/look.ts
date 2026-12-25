// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The music player's own choices, kept with the account (/me/ui, musicPlayer): how the cover looks, what is behind
// the player, where things sit over the visualizer, and karaoke's choices. One look for every song, and any song can
// have its own, which wins.
import { useCallback, useEffect, useRef, useState } from 'react'
import { tk } from '../../i18n'
import { getMyUi, setMyUi } from '../api/client.generated'
import type { Http } from '../api/http'

export type ArtStyle = 'square' | 'circle' | 'vinyl' | 'cd' | 'sleeve' | 'polaroid' | 'tilt' | 'drift' | 'deck' | 'cassette' | 'stack'
export type Backdrop = 'glow' | 'blur' | 'cover' | 'plain' | 'canvas' | 'visualizer'
export type CanvasPlace = 'behind' | 'art' | 'both'
export type LayoutId = 'classic' | 'side' | 'big' | 'minimal'
export type Look = { art: ArtStyle; layout: LayoutId; backdrop: Backdrop; canvasPlace: CanvasPlace; reflection: boolean; pulse: boolean }
export type VizArt = 'off' | 'centre' | 'left' | 'right' | 'corner' | 'canvas'
export type VizText = 'top' | 'middle' | 'bottom'
export type Behind = 'blur' | 'plain' | 'colour' | 'canvas'
export type MusicPrefs = {
  look: Look; songLooks: Record<string, Partial<Look>>
  /** A look of an album's own; a song's own wins over it. */
  albumLooks: Record<string, Partial<Look>>
  vizArt: VizArt; vizText: VizText; fade: boolean
  karBehind: Behind; karArt: boolean
  /** The way of taking the voice out that was chosen (KaraokeState.ways); empty for the server's first. */
  karWay: string
}

export const ART_STYLES: [ArtStyle, string][] = [['square', tk('Cover')], ['circle', tk('Round')], ['vinyl', tk('Record')], ['cd', tk('Disc')], ['sleeve', tk('Record in its sleeve')], ['polaroid', tk('Snapshot')], ['tilt', tk('Float')], ['drift', tk('Drift')], ['deck', tk('Record player')], ['cassette', tk('Cassette')], ['stack', tk('Stack')]]

/** What a cover look is made of, where it is more than the cover in a shape. A look is one record here and nothing
 *  else: ArtView draws any of them with the same few parts and art.css gives the materials, so one more look is one
 *  more entry. Sizes are parts of a whole (0 to 1), so the apps can draw from the same numbers. */
export type ArtParts = {
  /** What turns, and what it is made of. */
  platter?: 'vinyl' | 'disc'
  /** A deck under the platter with an arm over it: its angle in degrees at rest, at the song's start and at its end. */
  arm?: [number, number, number]
  /** A tape with two reels: a full and an empty reel's radius, against the shell's width. */
  reels?: { full: number; empty: number }
  /** How many of the next songs' covers stand behind this one. */
  behind?: number
  /** The whole's width against its height. Without one it is what the sleeve and the platter standing out of it need. */
  wide?: number
  /** The cover as a square sleeve, the platter standing out of its inline-end side. */
  sleeve: boolean
  /** How much of the platter's width stands out of the sleeve. */
  out: number
  /** The platter's width against the sleeve's side, or against the whole where there is no sleeve. */
  size: number
  /** The cover on the platter, against the platter: a label in the middle, or 1 for printed all over. */
  label: number
  /** The hole in the middle, against the platter. */
  hole: number
  /** Seconds for one turn. 1.8 is 33 and a third turns a minute. */
  turn: number
}
export const ART_PARTS: Partial<Record<ArtStyle, ArtParts>> = {
  vinyl: { platter: 'vinyl', sleeve: false, out: 0, size: 1, label: 0.38, hole: 0.032, turn: 1.8 },
  cd: { platter: 'disc', sleeve: false, out: 0, size: 1, label: 1, hole: 0.26, turn: 3.2 },
  sleeve: { platter: 'vinyl', sleeve: true, out: 0.5, size: 0.94, label: 0.38, hole: 0.032, turn: 1.8 },
  deck: { platter: 'vinyl', sleeve: false, out: 0, size: 0.88, label: 0.38, hole: 0.032, turn: 1.8, arm: [0, 24, 43], wide: 1.24 },
  cassette: { sleeve: false, out: 0, size: 1, label: 1, hole: 0, turn: 2.4, reels: { full: 0.12, empty: 0.065 }, wide: 1.58 },
  stack: { sleeve: false, out: 0, size: 0.78, label: 1, hole: 0, turn: 0, behind: 2, wide: 1.12 },
}
/** Where things stand, apart from how the cover looks. A layout is one record here and one block in layouts.css. Sizes
 *  are in text sizes (rem), so the apps can use the same numbers. */
export type Layout = {
  id: LayoutId; name: string
  /** The cover's largest side. */
  art: number
  /** The room kept under the cover for the words and controls (0 where they are beside it or over it). */
  under: number
  /** The song title's largest size. */
  title: number
  /** What a phone shows instead: the version that fits it. */
  phone: LayoutId
}
export const LAYOUTS: Layout[] = [
  { id: 'classic', name: tk('Classic'), art: 44, under: 16, title: 2.375, phone: 'classic' },
  { id: 'side', name: tk('Side by side'), art: 44, under: 0, title: 3, phone: 'classic' },
  { id: 'big', name: tk('Big cover'), art: 44, under: 22, title: 3, phone: 'big' },
  { id: 'minimal', name: tk('Minimal'), art: 12, under: 24, title: 5, phone: 'minimal' },
]
export const layoutOf = (id: LayoutId, phone: boolean): Layout => {
  const found = LAYOUTS.find((x) => x.id === id) ?? LAYOUTS[0]
  return phone ? LAYOUTS.find((x) => x.id === found.phone) ?? found : found
}
export const BACKDROPS: [Backdrop, string][] = [['glow', tk('Glow')], ['blur', tk('Blurred cover')], ['cover', tk('Whole cover')], ['plain', tk('Plain')], ['canvas', tk('Canvas video')], ['visualizer', tk('Visualizer')]]
export const CANVAS_PLACES: [CanvasPlace, string][] = [['behind', tk('Behind everything')], ['art', tk('In the cover’s place')], ['both', tk('Both')]]
export const VIZ_ART: [VizArt, string][] = [['off', tk('Hidden')], ['centre', tk('In the middle')], ['left', tk('On the left')], ['right', tk('On the right')], ['corner', tk('Small, in the corner')], ['canvas', tk('Canvas video, in the middle')]]
export const VIZ_TEXT: [VizText, string][] = [['top', tk('Top')], ['middle', tk('Middle')], ['bottom', tk('Bottom')]]
export const BEHIND: [Behind, string][] = [['blur', tk('Blurred cover')], ['plain', tk('Plain')], ['colour', tk('Cover colour')], ['canvas', tk('Canvas video')]]
export const MAX_SONG_LOOKS = 400

const pick = <T extends string>(v: unknown, ok: [T, string][], or: T): T => (ok.some(([id]) => id === v) ? (v as T) : or)
const object = (v: unknown): Record<string, unknown> => (v && typeof v === 'object' && !Array.isArray(v) ? v as Record<string, unknown> : {})

export const DEFAULT_LOOK: Look = { art: 'square', layout: 'classic', backdrop: 'canvas', canvasPlace: 'behind', reflection: true, pulse: false }

function partLook(v: unknown): Partial<Look> {
  const s = object(v), out: Partial<Look> = {}
  if (ART_STYLES.some(([id]) => id === s.art)) out.art = s.art as ArtStyle
  if (LAYOUTS.some((x) => x.id === s.layout)) out.layout = s.layout as LayoutId
  if (BACKDROPS.some(([id]) => id === s.backdrop)) out.backdrop = s.backdrop as Backdrop
  if (CANVAS_PLACES.some(([id]) => id === s.canvasPlace)) out.canvasPlace = s.canvasPlace as CanvasPlace
  if (typeof s.reflection === 'boolean') out.reflection = s.reflection
  if (typeof s.pulse === 'boolean') out.pulse = s.pulse
  return out
}

const ownLooks = (v: unknown) => Object.fromEntries(Object.entries(object(v)).slice(-MAX_SONG_LOOKS).map(([k, x]) => [k, partLook(x)]))

export function readPrefs(v: unknown): MusicPrefs {
  const s = object(v)
  return {
    look: { ...DEFAULT_LOOK, ...partLook(s.look) },
    songLooks: ownLooks(s.songLooks),
    albumLooks: ownLooks(s.albumLooks),
    vizArt: pick(s.vizArt, VIZ_ART, 'off'), vizText: pick(s.vizText, VIZ_TEXT, 'bottom'), fade: s.fade === true,
    karBehind: pick(s.karBehind, BEHIND, 'blur'), karArt: s.karArt === true,
    karWay: typeof s.karWay === 'string' ? s.karWay.slice(0, 40) : '',
  }
}

/** A song's or an album's own look changed (null: forgotten), the newest kept. */
export function setSongLook(songs: MusicPrefs['songLooks'], id: string, patch: Partial<Look> | null): MusicPrefs['songLooks'] {
  const next = { ...songs }
  const now = patch ? { ...next[id], ...patch } : null
  delete next[id]
  if (now) next[id] = now
  const keys = Object.keys(next)
  for (const k of keys.slice(0, Math.max(0, keys.length - MAX_SONG_LOOKS))) delete next[k]
  return next
}

export function useMusicPrefs(http: Http) {
  const [prefs, setPrefs] = useState(() => readPrefs(null))
  const now = useRef(prefs)
  const writes = useRef(Promise.resolve())
  const changed = useRef(false)
  useEffect(() => {
    getMyUi(http).then((ui) => { if (!changed.current) { now.current = readPrefs(ui.document.musicPlayer); setPrefs(now.current) } }, () => {})
  }, [http])
  const change = useCallback((to: Partial<MusicPrefs>) => {
    changed.current = true
    now.current = { ...now.current, ...to }
    setPrefs(now.current)
    writes.current = writes.current.then(async () => {
      const ui = await getMyUi(http)
      await setMyUi(http, { document: { ...ui.document, musicPlayer: now.current } })
    }).catch(() => { /* the next change tries again */ })
  }, [http])
  return [prefs, change] as const
}
