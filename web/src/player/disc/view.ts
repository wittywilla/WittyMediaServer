// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// How the page for a disc joins the player to what the viewer chose: the viewing preferences the app keeps become the
// player's own, a change the player makes goes back, and the address says how to start. All of it pure, so it is tested
// without a browser.
import { driveSoundsOn, type ViewPrefs } from '../viewPrefs.ts'
import type { DiscPrefs } from './prefs'
import type { Start } from './types'

/** The player's choices from the viewer's saved ones: the disc's start is "menu" or "film" there, "menu" or "title" here. */
export function discPrefsOf(v: ViewPrefs): DiscPrefs {
  return {
    start: v.discStart === 'film' ? 'title' : 'menu',
    insertAnimation: v.insertAnimation,
    driveSounds: driveSoundsOn(v),
    forcedSubs: v.forcedSubs, subtitleSize: v.subtitleSize, remoteStyle: v.remoteStyle, remote: v.remote,
    seekBar: v.seekBar, chapterMarks: v.chapterMarks, hideAfter: v.hideAfter, discLocks: v.discLocks,
    picture: v.picture, stereo: v.stereo, stereoOut: v.stereoOut, scenesPause: v.scenesPause,
  }
}

/** A change the player made (3D off, the remote shown), as the viewer's saved choices keep it. */
export function viewChangeOf(c: Partial<DiscPrefs>): Partial<ViewPrefs> {
  const { start, ...rest } = c
  const out: Partial<ViewPrefs> = { ...rest }
  if (start !== undefined) out.discStart = start === 'title' ? 'film' : 'menu'
  return out
}

/** The number a disc's saved choices are kept under: the item's own number, or, for one that is not a number, a stable
 *  negative one made from its name, so it never meets a real item's. */
export function discKey(module: string, item: string): number {
  const n = Number(item)
  if (item.trim() !== '' && Number.isInteger(n) && n >= 0) return n
  let h = 0x811c9dc5
  for (const ch of `${module}/${item}`) { h ^= ch.codePointAt(0)!; h = Math.imul(h, 0x01000193) >>> 0 }
  return -1 - (h & 0x7fffffff)
}

export type DiscQuery = {
  /** Where the disc starts; none leaves it to the viewer's start choice. */
  start?: Start
  /** The viewer's start choice, overridden by the address (mode=title with no title named: the film). */
  startPref?: DiscPrefs['start']
  /** The "insert the disc" animation: only on a fresh open, never when resuming or when a title or chapter is named. */
  insert: boolean
  /** The disc's own insert effect, set for everyone in its "Disc settings" (fx=on|off): it wins over the viewer's
   *  choice. None: the viewer's choice. */
  fx?: boolean
  angle?: number
  /** The DVD parental level (1 to 8) that chooses a version of the film. The server never goes past its own limit. */
  parental?: number
  /** Where the person got to in the disc's film, when the address names no title (the app resuming it). */
  resumeSec?: number
  /** A sound track or subtitle track named by its number on the disc (what a remote sends), or by language. */
  audioStream?: number
  subtitleStream?: number
  audioLanguage?: string
  subtitleLanguage?: string
}

const MENUS = ['root', 'title', 'audio', 'subpicture', 'angle', 'chapter'] as const
const whole = (v: string | null): number | undefined => (v != null && /^\d+$/.test(v.trim()) ? Number(v) : undefined)

/** Reads the address: ?mode=menu|title, fx=on|off, menu, menuVts, ttn, chapter, episode, t (seconds in), resume, angle, audio and
 *  subtitle (a track's number, a language, or "off" for subtitles). Without a mode, a named title is played and
 *  anything else follows the viewer's start choice. */
export function discQuery(search: string): DiscQuery {
  const q = new URLSearchParams(search)
  const ttn = whole(q.get('ttn')), chapter = whole(q.get('chapter')), episode = whole(q.get('episode'))
  const sec = q.get('t') != null && /^\d+(\.\d+)?$/.test(q.get('t')!) ? Number(q.get('t')) : undefined
  const resume = q.get('resume') === '1' || q.get('resume') === 'true' || sec !== undefined
  const mode = q.get('mode')
  const out: DiscQuery = { insert: !resume && ttn === undefined && chapter === undefined }

  if (mode === 'menu') {
    const menu = MENUS.find((m) => m === q.get('menu')) ?? 'root'
    out.start = { mode: 'menu', menu, vts: whole(q.get('menuVts')) }
    if (out.start.vts === undefined) delete out.start.vts
  } else if (ttn !== undefined) {
    if (episode !== undefined) out.start = { mode: 'item', ttn, item: episode }
    else if (sec !== undefined) out.start = { mode: 'from', ttn, chapter: chapter ?? 1, sec }
    else out.start = chapter !== undefined ? { mode: 'title', ttn, chapter } : { mode: 'title', ttn }
  } else if (mode === 'title') out.startPref = 'title'
  if (ttn === undefined && sec) out.resumeSec = sec

  const fx = q.get('fx')
  if (fx === 'on' || fx === 'off') out.fx = fx === 'on'

  const angle = whole(q.get('angle'))
  if (angle) out.angle = angle
  const parental = whole(q.get('parental'))
  if (parental && parental <= 8) out.parental = parental
  const audio = q.get('audio'), sub = q.get('subtitle')
  if (audio) { const n = whole(audio); if (n !== undefined) out.audioStream = n; else out.audioLanguage = audio }
  if (sub) { const n = whole(sub); if (sub === 'off') out.subtitleStream = -1; else if (n !== undefined) out.subtitleStream = n; else out.subtitleLanguage = sub }
  return out
}
