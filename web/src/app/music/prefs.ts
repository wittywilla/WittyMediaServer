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

export const volumeKept = () => read('wms.music.volume', 1, 0, 1)
export const keepVolume = (v: number) => write('wms.music.volume', v)
export const mutedKept = () => read('wms.music.muted', 0, 0, 1) === 1
export const keepMuted = (m: boolean) => write('wms.music.muted', m ? 1 : 0)
export const speedKept = () => read('wms.music.speed', 1, 0.5, 3)
export const keepSpeed = (v: number) => write('wms.music.speed', v)
export const vocalsKept = () => read('wms.music.vocals', 0, 0, 1)
export const keepVocals = (v: number) => write('wms.music.vocals', v)
