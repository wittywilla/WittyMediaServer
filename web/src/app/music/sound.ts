// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// This device's own sound choices (speakers differ): how one song follows another and the equaliser.

import { tk } from '../../i18n'

export const EQ_FREQS = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000]

export const EQ_PRESETS: { id: string; name: string; gains: number[] }[] = [
  { id: 'flat', name: tk('Flat'), gains: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0] },
  { id: 'bass', name: tk('More bass'), gains: [6, 5, 3, 1, 0, 0, 0, 0, 0, 0] },
  { id: 'treble', name: tk('More treble'), gains: [0, 0, 0, 0, 0, 0, 1, 3, 5, 6] },
  { id: 'vocal', name: tk('Clear voices'), gains: [-2, -2, -1, 0, 2, 4, 4, 2, 0, -1] },
  { id: 'rock', name: tk('Rock'), gains: [4, 3, 1, -1, -1, 0, 2, 3, 4, 4] },
  { id: 'pop', name: tk('Pop'), gains: [-1, 0, 2, 3, 3, 1, 0, 0, 1, 1] },
  { id: 'classical', name: tk('Classical'), gains: [3, 2, 1, 0, 0, 0, 0, 1, 2, 3] },
  { id: 'jazz', name: tk('Jazz'), gains: [3, 2, 1, 1, -1, -1, 0, 1, 2, 3] },
  { id: 'night', name: tk('Quiet room'), gains: [-4, -3, -1, 0, 1, 2, 1, 0, -2, -3] },
  { id: 'speech', name: tk('Speech'), gains: [-6, -4, -2, 1, 3, 4, 3, 2, 0, -3] },
]

export const CROSSFADES = [0, 2, 4, 6, 8, 12]

export type Sound = {
  eqOn: boolean; eqPreset: string; eqGains: number[]; preamp: number
  gapless: boolean; crossfade: number
  /** Also between songs of one album, which are often meant to run together. */
  crossfadeAlbums: boolean
  /** Songs brought to one loudness: each by itself, or an album kept as it was made. */
  replayGain: 'off' | 'track' | 'album'
}

export const SOUND_DEFAULTS: Sound = { eqOn: false, eqPreset: 'flat', eqGains: EQ_PRESETS[0].gains, preamp: 0, gapless: true, crossfade: 0, crossfadeAlbums: false, replayGain: 'off' }
const KEY = 'wms.sound'

const within = (v: unknown, low: number, high: number) => (typeof v === 'number' && Number.isFinite(v) ? Math.max(low, Math.min(high, v)) : 0)

export function loadSound(): Sound {
  let s: Partial<Sound> = {}
  try { s = JSON.parse(localStorage.getItem(KEY) || '{}') ?? {} } catch { /* a private window */ }
  return {
    eqOn: s.eqOn === true,
    eqPreset: typeof s.eqPreset === 'string' ? s.eqPreset : 'flat',
    eqGains: Array.isArray(s.eqGains) && s.eqGains.length === EQ_FREQS.length ? s.eqGains.map((g) => within(g, -12, 12)) : SOUND_DEFAULTS.eqGains,
    preamp: within(s.preamp, -12, 12),
    gapless: s.gapless !== false,
    crossfade: within(s.crossfade, 0, 12),
    crossfadeAlbums: s.crossfadeAlbums === true,
    replayGain: s.replayGain === 'track' || s.replayGain === 'album' ? s.replayGain : 'off',
  }
}
export function saveSound(s: Sound) { try { localStorage.setItem(KEY, JSON.stringify(s)) } catch { /* for this visit only */ } }

/** How much of the person's volume each side of a crossfade has at p (0 to 1): equal power, so the middle doesn't dip. */
export const fadeLevels = (p: number) => ({ in: Math.sin((p * Math.PI) / 2), out: Math.cos((p * Math.PI) / 2) })

/** A title's own correction as a share of the person's volume. It only ever turns down. */
export const trimOf = (milliDb: number | undefined) => (milliDb ? Math.min(1, 10 ** (milliDb / 20000)) : 1)

/** iPhones and iPads fix an element's volume, and stop Web Audio when the screen locks. */
export const isAppleMobile = () => /iPad|iPhone|iPod/.test(navigator.userAgent) || (navigator.platform === 'MacIntel' && navigator.maxTouchPoints > 1)

/** The share of the person's volume a measured song plays at. It only ever turns down. */
export function gainShare(mode: Sound['replayGain'], l: { trackGainDb?: number; albumGainDb?: number }): number {
  const db = mode === 'off' ? undefined : mode === 'album' ? l.albumGainDb ?? l.trackGainDb : l.trackGainDb
  return db === undefined || !Number.isFinite(db) ? 1 : Math.min(1, 10 ** (db / 20))
}
