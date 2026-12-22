// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// The modules' views, as listViews says them: read once for the session and kept, read again after a failure. Play
// asks it which view plays an item's kind (playFor), and the view page finds its module in it.

import { getItem, listViews, type ViewList } from '../api/client.generated'
import type { Http } from '../api/http'
import { playPath } from '../player/media'
import { anyPlayers, playTarget, readerParams, readerTarget, viewPath, type Reading } from './bridge'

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
export async function playFor(http: Http, item: string, resume: boolean, kind?: string): Promise<string | null> {
  const own = playPath(item, { resume })
  let known = kind
  try {
    const list = await loadViews(http)
    if (!anyPlayers(list) && !list.modules.some((m) => m.readers.length > 0)) return own
    known ||= (await getItem(http, item)).kind
    if (isRead(known)) return await openBook(http, item, resume)
    const target = playTarget(list, known)
    return target ? viewPath(target.module, target.view, { item }) : own
  } catch (e) {
    // A book has no player to fall back to: the person is told why it didn't open.
    if (isRead(known)) throw e
    return own
  }
}

const isRead = (kind: string | undefined) => kind === 'book' || kind === 'comic'

/**
 * Where Read of a book or comic goes: the reader view of the module that reads its format, at the saved place unless it
 * is opened from the start. The app's own reader when no installed module has a view for it.
 */
export async function openBook(http: Http, id: string, resume: boolean): Promise<string | null> {
  const item = await getItem(http, id)
  const reading = await http.json<Reading>('GET', `/items/${encodeURIComponent(id)}/reader`)
  const target = readerTarget(await loadViews(http), reading.module, reading.format)
  // No module draws it: the app's own reader does, or says which module would.
  if (!target) return '/read/' + encodeURIComponent(id)
  return viewPath(target.module, target.view, readerParams(resume ? item : { ...item, progress: undefined }, reading))
}
