// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What a viewer chooses about watching a disc. Where these are kept belongs to the client contract; the player
// takes them as a prop, with these defaults for whatever is not given.

export type DiscPrefs = {
  /** How a disc starts when nothing says otherwise: its menu, its film, or as the disc itself decides. */
  start: 'menu' | 'title' | 'disc'
  /** The "insert the disc" animation, and the drive sounds in it. */
  insertAnimation: boolean
  driveSounds: boolean
  /** Forced captions (signs, foreign-language lines) while subtitles are off. */
  forcedSubs: boolean
  /** Subtitle scale, 0.75 to 1.5. */
  subtitleSize: number
  /** The on-screen remote: a sheet, a bar above the timeline, or a bar below it. */
  remoteStyle: 'sheet' | 'bar' | 'barBelow'
  remote: boolean
  seekBar: boolean
  chapterMarks: boolean
  /** Seconds before the controls hide; 0 never. */
  hideAfter: number
  /** Obey the disc's bans on seeking and skipping, as a disc player does. */
  discLocks: boolean
  picture: 'fit' | 'fill'
  /** 3D: two views side by side or over-under, shown as one eye's view or as red and cyan. */
  stereo: 'off' | 'sbs' | 'ou'
  stereoOut: '2d' | 'anaglyph'
  /** The scenes panel pauses the film: on a phone, a tablet or a TV, or on every screen. */
  scenesPause: 'touch' | 'always'
}

export const DEFAULT_PREFS: DiscPrefs = {
  start: 'menu', insertAnimation: true, driveSounds: true, forcedSubs: true, subtitleSize: 1, remoteStyle: 'sheet', remote: false,
  seekBar: true, chapterMarks: true, hideAfter: 3.5, discLocks: true, picture: 'fit', stereo: 'off', stereoOut: '2d', scenesPause: 'touch',
}

export const withDefaults = (p?: Partial<DiscPrefs>): DiscPrefs => ({ ...DEFAULT_PREFS, ...p })

/** Whether the disc forbids this action here (its locks) and the viewer has not turned its restrictions off. */
export const isLocked = (discLocks: boolean, locks: readonly string[] | undefined, what: string): boolean => discLocks && !!locks?.includes(what)
