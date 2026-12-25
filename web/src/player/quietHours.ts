// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Quiet hours for sound: between two times a person chooses, loud parts are played softer and voices are kept. The
// sums only (quietHours.test.mjs): the times, "turn off for this time", and the compressor's numbers.

export type QuietHours = { on: boolean; from: string; to: string }

export const DEFAULT_QUIET: QuietHours = { on: false, from: '22:00', to: '07:00' }

/** "HH:MM" as minutes after midnight; null for anything else. */
export function minutesOf(time: unknown): number | null {
  const m = typeof time === 'string' ? /^([01]?\d|2[0-3]):([0-5]\d)$/.exec(time) : null
  return m ? Number(m[1]) * 60 + Number(m[2]) : null
}

/** What was kept, made whole: anything that is not a time or a yes goes back to how it starts. */
export function quietFrom(kept: unknown): QuietHours {
  const v = (kept && typeof kept === 'object' ? kept : {}) as Partial<QuietHours>
  return {
    on: v.on === true,
    from: minutesOf(v.from) === null ? DEFAULT_QUIET.from : v.from!,
    to: minutesOf(v.to) === null ? DEFAULT_QUIET.to : v.to!,
  }
}

/** Whether a moment of the day is inside the hours, which may cross midnight. The start is inside, the end is not; the
 * same time twice is no hours at all. */
export function inHours(minute: number, from: string, to: string): boolean {
  const a = minutesOf(from), b = minutesOf(to)
  if (a === null || b === null || a === b) return false
  return a < b ? minute >= a && minute < b : minute >= a || minute < b
}

/** Whether the sound is to be quieted now. skippedUntil: a moment in ms, from "turn off for now". */
export function quietNow(now: Date, q: QuietHours, skippedUntil = 0): boolean {
  return q.on && now.getTime() >= skippedUntil && inHours(now.getHours() * 60 + now.getMinutes(), q.from, q.to)
}

/** When these hours next end, by this device's clock: what "turn off for now" lasts until. */
export function hoursEnd(now: Date, to: string): number {
  const b = minutesOf(to) ?? 0
  const end = new Date(now)
  end.setHours(Math.floor(b / 60), b % 60, 0, 0)
  if (end.getTime() <= now.getTime()) end.setDate(end.getDate() + 1)
  return end.getTime()
}

export const RATIO = 4
const THRESHOLD_DB = -24

/**
 * The compressor for a player at this volume (0 to 1). The browser turns the sound down before the compressor hears it,
 * so the threshold goes down with the volume. A browser's compressor also turns everything up by itself (0.6 of what it
 * takes from the loudest sound); `trim` takes that back, so that voices stay as loud as they were.
 */
export function compressorFor(volume: number): { threshold: number; trim: number } {
  const threshold = Math.max(-100, THRESHOLD_DB + 20 * Math.log10(Math.min(1, Math.max(0.01, volume))))
  const lifted = 0.6 * -threshold * (1 - 1 / RATIO)
  return { threshold, trim: 10 ** (-lifted / 20) }
}
