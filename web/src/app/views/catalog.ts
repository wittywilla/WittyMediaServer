// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// The modules' views, as listViews says them: read once for the session and kept, read again after a failure. Play
// asks it which view plays an item's kind (playFor), and the view page finds its module in it.

import { getItem, listViews, type ViewList } from '../api/client.generated'
import type { Http } from '../api/http'
import { playPath } from '../player/media'
import { anyPlayers, playTarget, viewPath } from './bridge'

const kept = new WeakMap<Http, Promise<ViewList>>()

/** The views of every module that is on. Kept for this session's Http; a failure isn't kept. */
export function loadViews(http: Http, again = false): Promise<ViewList> {
  const was = kept.get(http)
  if (was && !again) return was
  const now = listViews(http)
  kept.set(http, now)
  now.catch(() => { if (kept.get(http) === now) kept.delete(http) })
  return now
}

/** Forgets the kept list, after a module was installed, removed, turned on or off or updated (the module event). */
export function forgetViews(http: Http): void { kept.delete(http) }

/**
 * Where Play of an item goes: a module's player view, opened with {item}, when one claims the item's kind; else the
 * app's own player. `kind` is what the action said, when it said; it is asked of the server only when some module
 * plays something, so a server with no players costs no more than before. Anything that fails (a server without
 * listViews yet, an item that can't be read) leaves Play to the app's own player.
 */
export async function playFor(http: Http, item: string, resume: boolean, kind?: string): Promise<string> {
  const own = playPath(item, { resume })
  try {
    const list = await loadViews(http)
    if (!anyPlayers(list)) return own
    const known = kind || (await getItem(http, item)).kind
    const target = playTarget(list, known)
    return target ? viewPath(target.module, target.view, { item }) : own
  } catch {
    return own
  }
}
