// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The player's decisions that need no screen: what a key does, what a chapter step does, where a tap landed on the
// disc's frame, which buttons a menu shows. Kept apart so they can be tested without a browser.
import type { MenuButton, Presentation } from './types'

/** What a keyboard or media key asks of the player, whatever the key is called. */
export type Command =
  | 'toggle' | 'menu' | 'title' | 'remote' | 'fullscreen' | 'audio' | 'subtitle' | 'next' | 'prev' | 'stop' | 'rew' | 'ff' | 'back'
  | 'play' | 'pause' | 'enter' | 'up' | 'down' | 'left' | 'right' | `digit${number}`

const KEYS: Record<string, Command> = {
  ' ': 'toggle', k: 'toggle', MediaPlayPause: 'toggle', MediaPlay: 'play', MediaPause: 'pause',
  m: 'menu', ContextMenu: 'menu', t: 'title', r: 'remote', f: 'fullscreen', a: 'audio', s: 'subtitle',
  PageDown: 'next', n: 'next', MediaTrackNext: 'next', PageUp: 'prev', p: 'prev', MediaTrackPrevious: 'prev',
  MediaStop: 'stop', MediaRewind: 'rew', j: 'rew', MediaFastForward: 'ff', l: 'ff', // j and l: a controller's shoulder buttons
  Escape: 'back', GoBack: 'back', BrowserBack: 'back', Back: 'back', XF86Back: 'back', Backspace: 'back',
  Enter: 'enter', ArrowUp: 'up', ArrowDown: 'down', ArrowLeft: 'left', ArrowRight: 'right',
}

/** The command for a key (`KeyboardEvent.key`), or null when the player has nothing for it. */
export function commandFor(key: string): Command | null {
  if (/^[0-9]$/.test(key)) return `digit${key}` as Command
  return KEYS[key] ?? null
}

/** The key a Blu-ray's Java applications are sent for a keyboard key: the arrows, Enter, Menu, and F1 to F4 as the colours. */
const JAVA_KEYS: Record<string, string> = {
  ArrowUp: 'up', ArrowDown: 'down', ArrowLeft: 'left', ArrowRight: 'right', Enter: 'enter', m: 'menu', ContextMenu: 'menu',
  F1: 'red', F2: 'green', F3: 'yellow', F4: 'blue',
}
export const javaKeyFor = (key: string): string | null => (/^[0-9]$/.test(key) ? 'digit' + key : JAVA_KEYS[key] ?? null)

/** The keys that are a disc's own while its Java menu is up: those its applications take, and Back. */
export const discKeyFor = (key: string): string | null => javaKeyFor(key) ?? (commandFor(key) === 'back' ? 'back' : null)

/**
 * Whether a disc's menu is up, so the remote's keys are the disc's: a Java menu, or a DVD's or Blu-ray's own menu from
 * the moment its picture starts (its buttons may light up seconds later), and a pop-up menu over the film.
 */
export const menuHasKeys = (p: Pick<Presentation, 'kind' | 'bdj'> | null, java: boolean, popup: boolean): boolean =>
  java || (!!p && !p.bdj && (p.kind === 'menu' || popup))

/** How much of its picture a Java menu has to draw, of 1, before it counts as being up over a film. */
export const DRAWN_SHARE = 0.005

/** How much of a picture is drawn, of 1, from its pixels (red, green, blue and alpha, a byte each). */
export function drawnShare(rgba: ArrayLike<number>): number {
  let drawn = 0
  for (let i = 3; i < rgba.length; i += 4) if (rgba[i] > 8) drawn++
  return rgba.length ? drawn / (rgba.length / 4) : 0
}

/**
 * Whether a disc's Java menu is what the viewer is in: before the film, whenever its applications have drawn something
 * (a pop-up menu over the film), and in a long loop that isn't the film and allows neither pausing nor seeking.
 */
export function inJavaMenu(p: Pick<Presentation, 'kind' | 'title' | 'bdj'> | null, main: number | undefined, drawn: boolean): boolean {
  if (!p?.bdj || p.kind === 'stop') return false
  if (p.kind === 'menu' || drawn) return true
  return !!p.title && p.title.ttn !== main && !!p.title.locks?.includes('pause') && p.title.locks.includes('seek')
}

/**
 * The disc's own key that Skip sends while one of a Java disc's clips plays, if its rules allow one. Not over a menu the
 * disc has drawn, and not for a picture that loops: neither is an intro.
 */
export function skipKey(p: Pick<Presentation, 'kind' | 'media' | 'bdj'> | null, drawn: boolean): 'next' | 'menu' | null {
  if (drawn || p?.kind !== 'menu' || p.media?.type !== 'clip' || p.media.loop) return null
  return p.bdj?.skip ?? null
}

/** A disc's label as a name: discs write THE_FILM where they mean The Film. */
export function labelName(label: string | undefined): string {
  const s = (label ?? '').replace(/_+/g, ' ').trim()
  return /[a-z]/.test(s) ? s : s.toLowerCase().replace(/(^|\s)\p{L}/gu, (c) => c.toUpperCase())
}

export type ChapterStep =
  | { do: 'seek'; to: number }
  | { do: 'key'; key: 'prev' }
  | { do: 'ended' }
  | null

/**
 * What the next or previous scene does at time `t` among the chapters' start times. Next on the last scene (or in a
 * one-scene clip such as a warning or trailer) moves on to what the disc plays next instead of starting the scene
 * again; previous on a slideshow's first picture and earlier is the disc's previous item; previous more than three
 * seconds into a scene starts that scene over.
 */
export function stepChapter(chapters: number[], t: number, dir: 1 | -1): ChapterStep {
  if (dir === -1 && chapters.length <= 1 && t < 3) return { do: 'key', key: 'prev' }
  const cur = Math.max(0, chapters.filter((c) => c <= t + 1).length - 1)
  if (dir === 1 && cur >= chapters.length - 1) return { do: 'ended' }
  if (!chapters.length) return null
  if (dir === -1 && t - chapters[cur] > 3) return { do: 'seek', to: chapters[cur] }
  return { do: 'seek', to: chapters[Math.min(chapters.length - 1, Math.max(0, cur + dir))] }
}

export type Rect = { left: number; top: number; width: number; height: number }

/** Where a tap landed on the disc's 1920x1080 frame, or null when it was outside the picture. */
export function framePoint(clientX: number, clientY: number, stage: { left: number; top: number }, rect: Rect): { x: number; y: number } | null {
  if (!rect.width || !rect.height) return null
  const x = Math.round(((clientX - stage.left - rect.left) / rect.width) * 1920)
  const y = Math.round(((clientY - stage.top - rect.top) / rect.height) * 1080)
  return x < 0 || y < 0 || x >= 1920 || y >= 1080 ? null : { x, y }
}

/** The picture's place in a stage: the disc's own shape, as large as fits (or, filling, as small as covers). */
export function pictureRect(W: number, H: number, aspect: string | undefined, fill: boolean, ratio = 1): Rect {
  const ar = aspect === '4:3' ? 4 / 3 : 16 / 9
  let w = W, h = W / ar
  if (fill ? h < H : h > H) { h = H; w = H * ar }
  // On whole screen pixels: at 125% or 150% scaling a fraction of a pixel is enough for some browsers to draw the video
  // somewhere other than its box.
  const px = (v: number) => Math.round(v * ratio) / ratio
  return { left: px((W - w) / 2), top: px((H - h) / 2), width: px(w), height: px(h) }
}

/** Whether a menu's buttons are on at `t`: from buttonsFromSec until buttonsUntilSec (a looping clip brings them back). */
export const buttonsOn = (m: Pick<NonNullable<Presentation['menu']>, 'buttonsFromSec' | 'buttonsUntilSec'> | undefined, t: number): boolean =>
  (!m?.buttonsFromSec || t >= m.buttonsFromSec) && (!m?.buttonsUntilSec || t < m.buttonsUntilSec)

/** The button a direction leads to from `cur`, along the disc's own links; null when the link goes nowhere (or back to itself). */
export function neighbour(buttons: MenuButton[], cur: MenuButton | undefined, dir: 'up' | 'down' | 'left' | 'right'): MenuButton | null {
  if (!cur) return null
  const to = buttons.find((b) => b.n === cur[dir])
  return !to || to.n === cur.n ? null : to
}

/** Subtitle windows are fetched in this many seconds at a time (the route allows ten minutes at most). */
export const SUB_WINDOW = 120

/** The subtitle window a time falls in, and whether the next one should be fetched already. */
export function subWindow(t: number): { w: number; prefetch: boolean } {
  const w = Math.floor(t / SUB_WINDOW)
  return { w, prefetch: t - w * SUB_WINDOW > SUB_WINDOW * 0.7 }
}

/** The film a disc's Play movie plays: its main title, which on a Blu-ray may be playlist 0. */
export const filmTitle = (main: number | undefined): number => (main != null && main >= 0 ? main : 1)

/** The two views of a 3D picture of W by H, side by side or one over the other: where each is, the left eye's first. */
export function eyeRects(mode: 'sbs' | 'ou', W: number, H: number): [Rect, Rect] {
  const width = mode === 'sbs' ? W / 2 : W, height = mode === 'sbs' ? H : H / 2
  return [{ left: 0, top: 0, width, height }, { left: W - width, top: H - height, width, height }]
}

/**
 * A series disc's episodes that are titles of their own, each once, in viewing order: these keep a place each. None
 * when there is one title or none, as for episodes that are parts of one title (play all), which keep the film's.
 */
export function seriesTitles(episodes: readonly number[]): number[] {
  const own = [...new Set(episodes)]
  return own.length > 1 ? own.slice(0, 99) : []
}

/**
 * Whether where `ttn` got to is the person's place in this disc as a whole: only the main title's is, so menus, trailers
 * and extras save nothing. An episode of a series disc keeps a place of its own instead (seriesTitles): one episode's
 * end would otherwise mark the whole disc watched.
 */
export function savesProgress(main: number | undefined, ttn: number, episodes: readonly number[]): boolean {
  if (main == null || ttn !== main) return false
  return !seriesTitles(episodes).includes(main)
}
