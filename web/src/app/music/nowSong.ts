// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The song the music player is on, for the pages to mark its row. Kept apart from the player, which loads later.
import { useSyncExternalStore } from 'react'

export type NowSong = { current: { id: string } | null; playing: boolean }

const NONE: NowSong = { current: null, playing: false }
let now = NONE
const listeners = new Set<() => void>()

export function setNowSong(itemId: string | null, playing: boolean) {
  if ((now.current?.id ?? null) === itemId && now.playing === playing) return
  now = itemId ? { current: { id: itemId }, playing } : NONE
  listeners.forEach((f) => f())
}

const watch = (f: () => void) => { listeners.add(f); return () => { listeners.delete(f) } }
export const useNowSong = () => useSyncExternalStore(watch, () => now)
