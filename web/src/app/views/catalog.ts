// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// The modules' views, as listViews says them: read once for the session and kept, read again after a failure. Play
// asks it which view plays an item's kind (playFor), and the view page finds its module in it.

import { getItem, listViews, type Item, type ViewList } from '../api/client.generated'
import type { Http } from '../api/http'
import { modulePlayPath } from '../listen/modulePlay'
import { playPath } from '../player/media'
import { anyPlayers, playTarget, readerParams, readerTarget, viewPath, type Reading } from './bridge'
import { ownPage } from './kinds'

const kept = new WeakMap<Http, Promise<ViewList>>()

/** The views of every module that is on. Kept for this session's Http; a failure isn't kept. */
export function loadViews(http: Http, again = false): Promise<ViewList> {
  const was = kept.get(http)
  if (was && !again) return was
  const now = listViews(http)
  kept.set(http, now)
  now.then((list) => { if (!goesBy.has(http)) goesBy.set(http, list.mark) }, () => { if (kept.get(http) === now) kept.delete(http) })
  return now
}

/**
 * A module's `world` is a whole interface of its own, such as WittyPlay's games: it stands in for the page it names as its
 * fallback, and for a library of the kind its module plays. `page` is the page asked for, `kind` a library's kind.
 */
export function worldFor(list: ViewList, page: string, kind = ''): string | null {
  for (const m of list.modules) {
    const world = m.views.find((v) => v.name === 'world' && v.display === 'page')
    if (world && (world.fallback === page || (kind === 'games' && m.players.some((p) => p.mediaKinds.includes('game'))))) return viewPath(m.module, world.name)
  }
  return null
}

/** Forgets the kept list, after a module was installed, removed, turned on or off or updated (the module event). */
export function forgetViews(http: Http): void { kept.delete(http) }

const open = new Set<(list: ViewList) => void>()
// The mark the open views go by: the first list's, then the last one they heard of.
const goesBy = new WeakMap<Http, string>()

/** Hears the new list once this person's limits changed, for the views that are open. */
export function onLimits(heard: (list: ViewList) => void): () => void {
  open.add(heard)
  return () => { open.delete(heard) }
}

/**
 * Reads the list again after something of this person changed (the me event), and tells the open views when it was their
 * limits, a module's switch or their role. True when it was, or when that isn't known.
 */
export async function lookAgain(http: Http): Promise<boolean> {
  const before = goesBy.get(http)
  const now = await loadViews(http, true)
  if (before === now.mark) return false
  goesBy.set(http, now.mark)
  for (const heard of [...open]) heard(now)
  return true
}

// The title whose page is open, asked for ahead of Play: what decides where it plays (its kind, its module, its library's
// kind) doesn't change while someone looks at it. One title, for a few minutes.
const SOON_MS = 5 * 60_000
let soon: { http: Http; item: string; at: number; answer: Promise<Item> } | null = null
export function playSoon(http: Http, item: string): void {
  if (soon?.http === http && soon.item === item && Date.now() - soon.at < SOON_MS) return
  const mine = { http, item, at: Date.now(), answer: getItem(http, item) }
  soon = mine
  mine.answer.catch(() => { if (soon === mine) soon = null })
}
const titleOf = (http: Http, item: string): Promise<Item> =>
  soon?.http === http && soon.item === item && Date.now() - soon.at < SOON_MS ? soon.answer : getItem(http, item)

/**
 * Where Play of an item goes: the app's page for an audiobook or a photo (kinds.ts), a module's player view, opened
 * with {item}, when one claims the item's kind, else the app's own player. `kind` is what the action said, when it said;
 * the title is asked of the server only when a module plays or reads something or there is a library of books,
 * audiobooks or photos, so other servers pay nothing. Anything that fails (a server without listViews yet, an item that
 * can't be read) leaves Play to the app's own player.
 */
export async function playFor(http: Http, item: string, resume: boolean, kind?: string, libraries: { id: string | number; type: string }[] = []): Promise<string | null> {
  const own = playPath(item, { resume })
  let known = kind
  try {
    const list = await loadViews(http).catch(() => null)
    const special = libraries.some((l) => ['books', 'audiobooks', 'photos'].includes(l.type))
    const modules = anyPlayers(list) || !!list?.modules.some((m) => m.readers.length > 0)
    if (!special && !modules && !isRead(known) && !ownPage(item, known)) return own
    // A chapter, album or clip says which it is only together with its library.
    // With players about, the title itself says whose it is (module, moduleKind); one that can't be read keeps its kind.
    const must = !known || (special && ['album', 'track', 'video'].includes(known))
    const got = must ? await titleOf(http, item) : anyPlayers(list) ? await titleOf(http, item).catch(() => undefined) : undefined
    known ||= got?.kind
    const page = ownPage(item, known, got && (got.libraryKind ?? libraries.find((l) => String(l.id) === got.libraryId)?.type), got?.runtimeMs)
    if (page) return page
    if (isRead(known)) return await openBook(http, item, resume)
    // A module's player that has no view: the app's own player plays what the server says (a radio station).
    const opener = list?.modules.find((m) => m.players.some((p) => p.open && (p.mediaKinds.includes(known ?? '') || p.mediaKinds.includes(got?.moduleKind ?? ''))))
    if (opener) return modulePlayPath(opener.module, { item })
    const target = playTarget(list, known, got)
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
