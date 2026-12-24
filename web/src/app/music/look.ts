// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The music player's own choices, kept with the account (/me/ui, musicPlayer): how the cover looks, what is behind
// the player, where things sit over the visualizer, and karaoke's choices. One look for every song, and any song can
// have its own, which wins.
import { useCallback, useEffect, useRef, useState } from 'react'
import { tk } from '../../i18n'
import { getMyUi, setMyUi } from '../api/client.generated'
import type { Http } from '../api/http'

export type ArtStyle = 'square' | 'circle' | 'vinyl' | 'cd' | 'sleeve' | 'polaroid' | 'tilt' | 'drift'
export type Backdrop = 'glow' | 'blur' | 'cover' | 'plain' | 'canvas' | 'visualizer'
export type CanvasPlace = 'behind' | 'art' | 'both'
export type Look = { art: ArtStyle; backdrop: Backdrop; canvasPlace: CanvasPlace; reflection: boolean; pulse: boolean }
export type VizArt = 'off' | 'centre' | 'left' | 'right' | 'corner' | 'canvas'
export type VizText = 'top' | 'middle' | 'bottom'
export type Behind = 'plain' | 'colour' | 'canvas'
export type KarPart = 'voice' | 'mix' | 'key' | 'timing' | 'voiceSettings'
export type MusicPrefs = {
  look: Look; songLooks: Record<string, Partial<Look>>
  vizArt: VizArt; vizText: VizText; fade: boolean
  karBehind: Behind; karArt: boolean; karHide: KarPart[]
}

export const ART_STYLES: [ArtStyle, string][] = [['square', tk('Cover')], ['circle', tk('Round')], ['vinyl', tk('Record')], ['cd', tk('Disc')], ['sleeve', tk('Record in its sleeve')], ['polaroid', tk('Snapshot')], ['tilt', tk('Float')], ['drift', tk('Drift')]]

/** What a cover look is made of, where it is more than the cover in a shape. A look is one record here and nothing
 *  else: ArtView draws any of them with the same few parts and art.css gives the materials, so one more look is one
 *  more entry. Sizes are parts of a whole (0 to 1), so the apps can draw from the same numbers. */
export type ArtParts = {
  /** What turns, and what it is made of. */
  platter: 'vinyl' | 'disc'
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
}
export const BACKDROPS: [Backdrop, string][] = [['glow', tk('Glow')], ['blur', tk('Blurred cover')], ['cover', tk('Whole cover')], ['plain', tk('Plain')], ['canvas', tk('Canvas video')], ['visualizer', tk('Visualizer')]]
export const CANVAS_PLACES: [CanvasPlace, string][] = [['behind', tk('Behind everything')], ['art', tk('In the cover’s place')], ['both', tk('Both')]]
export const VIZ_ART: [VizArt, string][] = [['off', tk('Hidden')], ['centre', tk('In the middle')], ['left', tk('On the left')], ['right', tk('On the right')], ['corner', tk('Small, in the corner')], ['canvas', tk('Canvas video, in the middle')]]
export const VIZ_TEXT: [VizText, string][] = [['top', tk('Top')], ['middle', tk('Middle')], ['bottom', tk('Bottom')]]
export const BEHIND: [Behind, string][] = [['plain', tk('Plain')], ['colour', tk('Cover colour')], ['canvas', tk('Canvas video')]]
export const KAR_PARTS: [KarPart, string][] = [['voice', tk('Voice')], ['mix', tk('Mix sliders')], ['key', tk('Key')], ['timing', tk('Timing')], ['voiceSettings', tk('Voice settings')]]
export const MAX_SONG_LOOKS = 400

const pick = <T extends string>(v: unknown, ok: [T, string][], or: T): T => (ok.some(([id]) => id === v) ? (v as T) : or)
const object = (v: unknown): Record<string, unknown> => (v && typeof v === 'object' && !Array.isArray(v) ? v as Record<string, unknown> : {})

export const DEFAULT_LOOK: Look = { art: 'square', backdrop: 'canvas', canvasPlace: 'behind', reflection: true, pulse: false }

function partLook(v: unknown): Partial<Look> {
  const s = object(v), out: Partial<Look> = {}
  if (ART_STYLES.some(([id]) => id === s.art)) out.art = s.art as ArtStyle
  if (BACKDROPS.some(([id]) => id === s.backdrop)) out.backdrop = s.backdrop as Backdrop
  if (CANVAS_PLACES.some(([id]) => id === s.canvasPlace)) out.canvasPlace = s.canvasPlace as CanvasPlace
  if (typeof s.reflection === 'boolean') out.reflection = s.reflection
  if (typeof s.pulse === 'boolean') out.pulse = s.pulse
  return out
}

export function readPrefs(v: unknown): MusicPrefs {
  const s = object(v)
  return {
    look: { ...DEFAULT_LOOK, ...partLook(s.look) },
    songLooks: Object.fromEntries(Object.entries(object(s.songLooks)).slice(-MAX_SONG_LOOKS).map(([k, x]) => [k, partLook(x)])),
    vizArt: pick(s.vizArt, VIZ_ART, 'off'), vizText: pick(s.vizText, VIZ_TEXT, 'middle'), fade: s.fade === true,
    karBehind: pick(s.karBehind, BEHIND, 'colour'), karArt: s.karArt === true,
    karHide: Array.isArray(s.karHide) ? KAR_PARTS.map(([id]) => id).filter((id) => (s.karHide as unknown[]).includes(id)) : [],
  }
}

/** A song's own look changed (null: forgotten), the newest kept. */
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
