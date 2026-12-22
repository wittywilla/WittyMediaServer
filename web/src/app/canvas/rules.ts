// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A canvas is a short silent video that loops behind a song or a title. It is decoration, so it gives way to
// everything: to someone who asked for less motion, to counted data, to a small machine, to a tab nobody is looking
// at. The rules alone, with nothing drawn.
import type { Canvas } from '../api/client.generated'

export type Device = {
  reducedMotion: boolean
  saveData: boolean
  /** A machine with very little memory or few processors. */
  weak: boolean
  /** This person turned canvases off. */
  off: boolean
}

export type Blocked = '' | 'off' | 'motion' | 'data' | 'weak' | 'away'

export function canvasBlocked(d: Device, info?: Pick<Canvas, 'limited'> | null): Blocked {
  if (d.off) return 'off'
  if (d.reducedMotion) return 'motion'
  if (d.saveData) return 'data'
  if (d.weak) return 'weak'
  if (info?.limited) return 'away'
  return ''
}

/** An administrator's page needs the answer whatever the device says, to offer making one. */
export const wantsListing = (d: Device, admin: boolean) => admin || canvasBlocked(d) === ''

/** How many of an album's songs are asked about. */
export const ALBUM_SAMPLE = 4

/** The canvas most of an album's songs share: the same file answers with the same size and length. */
export function albumPick<T extends { id: string; canvas: Canvas | null }>(all: T[]): T | null {
  const have = all.filter((x) => x.canvas?.available)
  const key = (x: T) => `${x.canvas!.sizeBytes}:${x.canvas!.durationMs}`
  const count = new Map<string, number>()
  for (const x of have) count.set(key(x), (count.get(key(x)) ?? 0) + 1)
  let best: T | null = null
  for (const x of have) if (!best || count.get(key(x))! > count.get(key(best))!) best = x
  return best
}

/** The seconds a cut may be. */
export const GEN_MIN_SEC = 2
export const GEN_MAX_SEC = 15
export const MAX_UPLOAD = 30 * 1024 * 1024
export const MAX_CLIP = 512 * 1024 * 1024

/** "90", "1:30" or "1:02:03" as seconds; null for anything else. */
export function parseClock(v: string): number | null {
  const parts = v.trim().split(':')
  if (parts.length > 3 || parts.some((p) => !/^\d+(\.\d+)?$/.test(p))) return null
  if (parts.slice(1).some((p) => Number(p) >= 60)) return null
  return parts.reduce((n, p) => n * 60 + Number(p), 0)
}

export type Range = { start: number; end: number }

/** A range kept inside the video, no shorter than min and no longer than max, by the end that is moving. */
export function fitRange(r: Range, moving: 'start' | 'end' | 'both', duration: number, min: number, max: number): Range {
  let { start, end } = r
  const tidy = (n: number) => Math.round(n * 100) / 100
  if (moving === 'both') {
    const len = end - start
    start = Math.max(0, Math.min(duration - len, start))
    return { start: tidy(start), end: tidy(start + len) }
  }
  if (moving === 'start') start = Math.max(0, end - max, Math.min(start, end - min))
  else end = Math.min(duration, start + max, Math.max(end, start + min))
  return { start: tidy(Math.max(0, start)), end: tidy(Math.min(duration, end)) }
}
