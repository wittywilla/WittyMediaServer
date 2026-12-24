// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useCallback, useEffect, useState } from 'react'

// Viewing preferences for the player. Those for all videos ("global") follow the person: the account keeps them
// (app/appearance/accountLook.ts), and this browser's copy is what a player reads at once. One item's (a disc's) are
// this browser's alone, and win.
//
// 3D is the exception: it's only ever kept for one item, whatever Apply to says.
// Saved for everything, it once turned 3D on for every disc, and a 2D picture
// shown as 3D is half of itself stretched to fill the screen.

export type ViewPrefs = {
  seekBar: boolean         // show the timeline
  chapterMarks: boolean    // chapter ticks on the timeline
  hideAfter: number        // seconds before controls hide (0 = never)
  subtitleSize: number     // subtitle scale, 0.75 - 1.5
  // How a video's subtitles stand out: white on a see-through black, white on solid black, white with a black edge, or
  // yellow on solid black. A disc draws its own.
  subtitleStyle: 'shaded' | 'box' | 'outline' | 'yellow'
  picture: 'fit' | 'fill'  // fit = black bars, fill = zoom to fill the screen
  remote: boolean          // show the DVD remote
  remoteStyle: 'sheet' | 'bar' | 'barBelow' // a movable remote sheet, or its buttons in a strip above or below the seek bar
  stereo: 'off' | 'sbs' | 'ou'    // the video is 3D: two views side by side, or one over the other
  stereoOut: '2d' | 'anaglyph'    // how to show 3D video: one eye's view flat, or red/cyan for anaglyph glasses
  forcedSubs: boolean      // discs: show forced captions (signs, foreign-language lines) while subtitles are off
  discLocks: boolean       // discs: obey a disc's bans on seeking and skipping, as a disc player does
  // The control bar: every button on it (detailed), the picture first with the rest in one Options sheet (simple), or
  // whichever suits the screen (auto: simple on a phone or tablet, detailed wider than 900 px).
  controls: 'auto' | 'detailed' | 'simple'
  // The scenes panel pauses the film while it's open: on a phone, a tablet or a TV, where it covers the picture
  // ('touch', the default), or on every screen, a computer's too ('always').
  scenesPause: 'touch' | 'always'
  // Discs only. What a disc does when it is inserted: opens on its menu, or skips the menus and plays the movie.
  discStart: 'menu' | 'film'
  insertAnimation: boolean // discs: the "insert the disc" animation before it plays
  driveSounds: boolean     // discs: the drive's sounds in that animation (none while the animation is off)
}

// Drive sounds are part of the insert animation: with the animation off, they are off too, whatever was kept.
export const driveSoundsOn = (p: Pick<ViewPrefs, 'insertAnimation' | 'driveSounds'>) => p.insertAnimation && p.driveSounds

export const DEFAULT_VIEW: ViewPrefs = { seekBar: true, chapterMarks: true, hideAfter: 3.5, subtitleSize: 1, subtitleStyle: 'shaded', picture: 'fit', remote: false, remoteStyle: 'sheet', stereo: 'off', stereoOut: '2d', forcedSubs: true, discLocks: true, controls: 'auto', scenesPause: 'touch', discStart: 'menu', insertAnimation: true, driveSounds: true }

const GLOBAL = 'wms.view'
const itemKey = (id: number) => `wms.view.item.${id}`
const stereoKey = (id: number) => `wms.view.3d.${id}`

type Stereo = Pick<ViewPrefs, 'stereo' | 'stereoOut'>
// split: what's shared (by Apply to) and what's this item's 3D alone.
function split(p: Partial<ViewPrefs>): [Partial<ViewPrefs>, Partial<Stereo>] {
  const { stereo, stereoOut, ...shared } = p
  const own: Partial<Stereo> = {}
  if (stereo !== undefined) own.stereo = stereo
  if (stereoOut !== undefined) own.stereoOut = stereoOut
  return [shared, own]
}

function read(key: string): Partial<ViewPrefs> | null {
  try { const v = localStorage.getItem(key); return v ? JSON.parse(v) : null } catch { return null }
}
function write(key: string, v: object | null) {
  try { v ? localStorage.setItem(key, JSON.stringify(v)) : localStorage.removeItem(key) } catch { /* ignore */ }
}

// The choices for every video on this device, as Settings, Appearance shows them. A disc or
// video with choices of its own keeps those.
// 3D is never one of them: it's kept for one item at a time (saveView).
export const globalView = (): ViewPrefs => ({ ...DEFAULT_VIEW, ...split(read(GLOBAL) || {})[0] })
export const setGlobalView = (patch: Partial<ViewPrefs>) => write(GLOBAL, split({ ...(read(GLOBAL) || {}), ...patch })[0])

// The account's part of the global preferences: what it says replaces the copy here, and what is changed here for every
// video is told to it. The disc choices it doesn't hold (HERE) stay this browser's.
const HERE = ['discStart', 'insertAnimation', 'driveSounds', 'subtitleStyle'] as const
const CAME = 'wms-view-global'
let tell: ((patch: Partial<ViewPrefs>) => void) | null = null
export function takeGlobalView(prefs: Partial<ViewPrefs>) {
  const was: Partial<ViewPrefs> = read(GLOBAL) || {}
  const here = Object.fromEntries(HERE.filter((k) => was[k] !== undefined).map((k) => [k, was[k]]))
  write(GLOBAL, { ...split(prefs)[0], ...here })
  if (typeof window !== 'undefined') window.dispatchEvent(new Event(CAME))
}
export function onGlobalView(told: (patch: Partial<ViewPrefs>) => void): () => void {
  tell = told
  return () => { if (tell === told) tell = null }
}

export type Scope = 'item' | 'global'

// upgradeStored brings what versions before 0.9 kept in this browser up to date, once (the
// wms.view.v marker says it's done): 3D taken out of the preferences saved for everything and
// for each item, where they kept it, and the old "remote" switch (wms.remote.video) moved into
// the preferences for everything. Remove it, and the marker, in 0.9.1.
const STORED_V = 'wms.view.v'
export function upgradeStored() {
  try {
    if (localStorage.getItem(STORED_V) === '9') return
    if (localStorage.getItem('wms.remote.video') === '1') write(GLOBAL, { ...(read(GLOBAL) || {}), remote: true })
    localStorage.removeItem('wms.remote.video')
    for (let i = localStorage.length - 1; i >= 0; i--) {
      const k = localStorage.key(i)
      if (!k || (k !== GLOBAL && !k.startsWith('wms.view.item.'))) continue
      const v = read(k)
      if (!v || !('stereo' in v || 'stereoOut' in v)) continue
      const [shared] = split(v)
      write(k, shared)
    }
    localStorage.setItem(STORED_V, '9')
  } catch { /* storage that can't be read has nothing stuck in it */ }
}

// loadView: the preferences in force for an item, and which scope they come from.
export function loadView(itemId: number): { prefs: ViewPrefs; scope: Scope } {
  upgradeStored()
  const g = read(GLOBAL), i = read(itemKey(itemId)), d3 = read(stereoKey(itemId))
  return { prefs: { ...DEFAULT_VIEW, ...(g || {}), ...(i || {}), ...(d3 || {}) } as ViewPrefs, scope: i ? 'item' : 'global' }
}

// saveView keeps a change: 3D for this item alone, the rest where scope says.
export function saveView(itemId: number, cur: ViewPrefs, patch: Partial<ViewPrefs>, scope: Scope): ViewPrefs {
  const prefs = { ...cur, ...patch }
  const [shared, own] = split(patch)
  if (Object.keys(own).length) {
    write(stereoKey(itemId), prefs.stereo === 'off' && prefs.stereoOut === DEFAULT_VIEW.stereoOut ? null : { stereo: prefs.stereo, stereoOut: prefs.stereoOut })
  }
  if (scope === 'item') write(itemKey(itemId), split(prefs)[0])
  else if (Object.keys(shared).length) { write(GLOBAL, { ...(read(GLOBAL) || {}), ...shared }); write(itemKey(itemId), null); tell?.(shared) }
  return prefs
}

// saveScope moves an item's preferences to its own, or to everything. 3D stays put.
export function saveScope(itemId: number, prefs: ViewPrefs, scope: Scope) {
  const [shared] = split(prefs)
  if (scope === 'item') write(itemKey(itemId), shared)
  else { write(itemKey(itemId), null); write(GLOBAL, shared); tell?.(shared) }
}

// useViewPrefs returns the effective preferences for an item, which scope
// they come from, and a setter that writes to the chosen scope.
export function useViewPrefs(itemId: number) {
  const [state, setState] = useState(() => loadView(itemId))
  useEffect(() => {
    const again = () => setState(loadView(itemId))
    window.addEventListener(CAME, again)
    return () => window.removeEventListener(CAME, again)
  }, [itemId])
  const update = useCallback((patch: Partial<ViewPrefs>, scope: Scope) => {
    setState((cur) => ({ prefs: saveView(itemId, cur.prefs, patch, scope), scope }))
  }, [itemId])
  const setScope = useCallback((scope: Scope) => {
    setState((cur) => { saveScope(itemId, cur.prefs, scope); return { ...cur, scope } })
  }, [itemId])
  return { prefs: state.prefs, scope: state.scope, update, setScope }
}

// Remembered track choices per disc, like a DVD player's memory: reapplied
// when the disc is inserted again.
export type DiscMemory = { audioLanguage?: string; subtitleLanguage?: string; subtitlesOff?: boolean; angle?: number }
const memKey = (id: number) => `wms.disc.${id}`
export const discMemory = (id: number): DiscMemory => (read(memKey(id)) as DiscMemory) || {}
export const rememberDisc = (id: number, patch: DiscMemory) => write(memKey(id), { ...discMemory(id), ...patch })
