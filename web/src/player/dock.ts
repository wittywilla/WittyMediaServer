// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useSyncExternalStore } from 'react'

// A WittyTV channel in the app's one player dock (PlayerDock): watched full screen on
// /tv/watch/:key, it stays here when the viewer goes elsewhere, and plays on in the mini player
// until it's closed, a film or episode starts, or the viewer goes back to the guide (whose own
// preview carries the channel on). `search` is the watch view's query, so a programme watched
// from its start expands back to the same. Kept outside React so the TV section's player
// (live.ts) can see it without importing the dock.
export type DockTv = { key: string; search: string }

let tv: DockTv | null = null
const subs = new Set<() => void>()

export const dockTv = () => tv
export function setDockTv(next: DockTv | null) {
  if (next === tv || (next && tv && next.key === tv.key && next.search === tv.search)) return
  tv = next
  subs.forEach((f) => f())
}
const subscribe = (f: () => void) => { subs.add(f); return () => { subs.delete(f) } }
export const useDockTv = () => useSyncExternalStore(subscribe, dockTv)
