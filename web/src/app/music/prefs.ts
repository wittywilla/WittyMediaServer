// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What this device remembers for the music player.
const read = (key: string, fallback: number, low: number, high: number) => {
  try {
    const v = localStorage.getItem(key)
    const n = v === null ? NaN : Number(v)
    return Number.isFinite(n) ? Math.max(low, Math.min(high, n)) : fallback
  } catch { return fallback }
}
const write = (key: string, value: number) => { try { localStorage.setItem(key, String(value)) } catch { /* for this visit only */ } }

/** The minutes a sleep timer offers, for music and for films and episodes. */
export const SLEEP_MINUTES = [15, 30, 45, 60, 90]

export const volumeKept = () => read('wms.music.volume', 1, 0, 1)
export const keepVolume = (v: number) => write('wms.music.volume', v)
export const mutedKept = () => read('wms.music.muted', 0, 0, 1) === 1
export const keepMuted = (m: boolean) => write('wms.music.muted', m ? 1 : 0)
// Remembered for each kind of thing heard: an audiobook's pace isn't a podcast's.
export const speedKept = (kind: string) => read('wms.speed.' + kind, 1, 0.5, 3)
export const keepSpeed = (kind: string, v: number) => write('wms.speed.' + kind, v)
export const collapsedKept = () => read('wms.audio.collapsed', 0, 0, 1) === 1
export const keepCollapsed = (c: boolean) => write('wms.audio.collapsed', c ? 1 : 0)
/** Karaoke's loudness for each account on this device: the singer, the music, and both together. */
export type Levels = { voice: number; music: number; track: number }
export const LEVELS: Levels = { voice: 0, music: 1, track: 1 }
export function levelsKept(person: string): Levels {
  const at = 'wms.karaoke.levels.' + person + '.'
  return { voice: read(at + 'voice', LEVELS.voice, 0, 1), music: read(at + 'music', LEVELS.music, 0, 1), track: read(at + 'track', LEVELS.track, 0, 1) }
}
export function keepLevels(person: string, l: Levels) {
  const at = 'wms.karaoke.levels.' + person + '.'
  write(at + 'voice', l.voice); write(at + 'music', l.music); write(at + 'track', l.track)
}
