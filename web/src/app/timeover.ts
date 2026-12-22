// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { Failed } from './api/http'

// A player tells the screen-time notice (ScreenTime.tsx) that the server refused to play because the time is over.
const listeners = new Set<() => void>()
export const onTimeOver = (f: () => void) => { listeners.add(f); return () => { listeners.delete(f) } }

/** Tells it, when that is why something wouldn't play. */
export function tellTimeOver(e: unknown) {
  if (e instanceof Failed && e.code === 'screen_time') for (const f of listeners) f()
}
