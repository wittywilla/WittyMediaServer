// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Counting down to a moment, apart from the pages (time.test.mjs).

/** Whole seconds until a moment in milliseconds: never less than 0, and 0 for no moment. */
export const secondsUntil = (until: number, now: number) => (until > now ? Math.ceil((until - now) / 1000) : 0)

/** Seconds as a clock shows them: 4:05, or 1:02:00. */
export function clock(seconds: number): string {
  const s = Math.max(0, Math.round(seconds)), h = Math.floor(s / 3600), m = Math.floor(s / 60) % 60
  const two = (n: number) => String(n).padStart(2, '0')
  return h ? `${h}:${two(m)}:${two(s % 60)}` : `${m}:${two(s % 60)}`
}
