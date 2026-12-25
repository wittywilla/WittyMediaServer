// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What is done to the chosen titles, over the server's own routes, and how each is taken back.

import type { Picked } from '../../sdui/selection'
import {
  addToCollection, addToWatchLater, browseTitles, clearWatched, getCollection, getItem, listCollections, listItems,
  moveTitle, removeFromCollection, removeFromWatchLater, saveProgress, setWatched,
  type BrowseTitlesQuery, type Collection, type CollectionTitles, type Item,
} from '../api/client.generated'
import type { Http } from '../api/http'

/** How far a long run has got, and whether it is to stop. */
export type Run = { stop: { stopped: boolean }; step: (done: number, of: number) => void }
/** What was done: how many titles, how many couldn't be, and how to take it back. */
export type Outcome = { done: number; failed: number; why?: unknown; undo?: () => Promise<void>; ids?: string[] }

const chunks = <T,>(all: T[], size: number): T[][] => Array.from({ length: Math.ceil(all.length / size) }, (_, i) => all.slice(i * size, (i + 1) * size))

// Several requests at a time, never the whole selection at once. One that fails doesn't end the rest.
async function each<T>(all: T[], run: Run | null, work: (one: T) => Promise<void>): Promise<{ done: T[]; failed: number; why?: unknown }> {
  const done: T[] = []
  let next = 0, failed = 0, why: unknown
  const lane = async () => {
    while (next < all.length && !run?.stop.stopped) {
      const one = all[next++]
      try { await work(one); done.push(one) } catch (e) { failed++; why = e }
      run?.step(done.length + failed, all.length)
    }
  }
  await Promise.all(Array.from({ length: 4 }, lane))
  return { done, failed, why }
}

// ---------------------------------------------------------------- everything that matches

// The page's own parameters, as browseTitles names them. One it can't say means the whole grid can't be asked for.
const SAME = ['search', 'genre', 'studio', 'network', 'tag', 'series', 'audio', 'audioFormat', 'edition', 'content', 'resolution', 'service'] as const
const NUMBERS = ['year', 'decade', 'within', 'minRating'] as const
const ORDER = ['sort', 'desc', 'seed', 'at', 'of', 'tab', 'season']

export function queryOf(library: string, search: string): BrowseTitlesQuery | null {
  const query: BrowseTitlesQuery & Record<string, unknown> = { library }
  for (const [key, value] of new URLSearchParams(search)) {
    if (!value || ORDER.includes(key)) continue
    if ((SAME as readonly string[]).includes(key)) query[key] = value
    else if ((NUMBERS as readonly string[]).includes(key)) query[key] = Number(value)
    else if (key === 'subtitle') query.subtitles = value
    else if (key === 'platform') query.service = value
    else if (key === 'watched') query.watched = value === 'yes'
    else if (key === 'kind' || key === 'titles') {
      if (value === 'dvd' || value === 'bluray') { query.titles = 'disc'; query.disc = value } else query.titles = value
    } else return null
  }
  return query
}

const pickedItem = (i: Item): Picked => ({ id: i.id.replace(/^show-/, ''), show: i.kind === 'show' || i.id.startsWith('show-'), title: i.title })

/** Every title the grid's filters find. null: the grid can't be asked for as a whole (or what was found isn't it). */
export async function allMatching(http: Http, query: BrowseTitlesQuery, total: number, run: Run): Promise<Picked[] | null> {
  const all: Picked[] = []
  for (let offset = 0; !run.stop.stopped; offset += 500) {
    const page = await browseTitles(http, { ...query, sort: 'title', limit: 500, offset })
    // The grid and the list have to be the same titles, or more would be chosen than is shown.
    if (total && page.total !== total) return null
    all.push(...page.items.map(pickedItem))
    run.step(all.length, page.total)
    if (!page.items.length || all.length >= page.total) break
  }
  return all
}

// ---------------------------------------------------------------- watched

async function under(http: Http, parent: string, run: Run): Promise<Item[]> {
  const out: Item[] = []
  let cursor: string | undefined
  do {
    const page = await listItems(http, { parent, limit: 200, ...(cursor ? { cursor } : {}) })
    for (const i of page.items) out.push(...(i.kind === 'season' || i.kind === 'show' ? await under(http, i.id, run) : [i]))
    cursor = page.nextCursor
  } while (cursor && !run.stop.stopped)
  return out
}

/** Marks them watched or not, and remembers where each was, episode by episode for a show. */
export async function markWatched(http: Http, chosen: Picked[], watched: boolean, run: Run): Promise<Outcome> {
  const before = new Map<string, Item['progress']>()
  const got = await each(chosen, run, async (one) => {
    const leaves = one.show ? await under(http, one.id, run) : [await getItem(http, one.id)]
    for (const leaf of leaves) {
      const was = leaf.progress
      if (watched ? was?.watched : !was || (!was.watched && !was.positionMs)) continue
      before.set(leaf.id, was)
      await (watched ? setWatched : clearWatched)(http, leaf.id)
    }
  })
  const undo = async () => {
    const back = await each([...before], null, ([id, was]) => (was ? saveProgress(http, id, { positionMs: was.positionMs, watched: was.watched }) : clearWatched(http, id)))
    if (back.failed) throw back.why
  }
  return { done: got.done.length, failed: got.failed, why: got.why, ids: got.done.map((c) => c.id), ...(before.size ? { undo } : {}) }
}

// ---------------------------------------------------------------- collections

const titlesOf = (chosen: Picked[]): CollectionTitles => ({
  items: chosen.filter((c) => !c.show).map((c) => c.id), shows: chosen.filter((c) => c.show).map((c) => c.id),
})

export const ownLists = async (http: Http): Promise<Collection[]> => (await listCollections(http)).collections.filter((c) => c.mine && c.kind !== 'smart')

async function holds(http: Http, id: string): Promise<Set<string>> {
  const out = new Set<string>()
  for (let offset = 0; ; offset += 200) {
    const page = await getCollection(http, id, { limit: 200, offset })
    for (const i of page.items) out.add(i.id.replace(/^show-/, ''))
    if (!page.more) return out
  }
}

/** Puts them in a collection. Undo takes out only what wasn't there before. null: Watch later, not made yet. */
export async function collect(http: Http, list: Collection | null, chosen: Picked[], run: Run): Promise<Outcome> {
  const later = !list || list.system === 'watchlater'
  const had = list ? await holds(http, list.id) : new Set<string>()
  const fresh = chosen.filter((c) => !had.has(c.id))
  const put: Picked[] = []
  let failed = 0, why: unknown
  for (const some of chunks(fresh, 2000)) {
    if (run.stop.stopped) break
    try {
      await (later ? addToWatchLater(http, titlesOf(some)) : addToCollection(http, list.id, titlesOf(some)))
      put.push(...some)
    } catch (e) { failed += some.length; why = e }
    run.step(put.length + failed, fresh.length)
  }
  const undo = async () => {
    for (const some of chunks(put, 2000)) await (later ? removeFromWatchLater(http, titlesOf(some)) : removeFromCollection(http, list.id, titlesOf(some)))
  }
  return { done: put.length, failed, why, ...(put.length ? { undo } : {}) }
}

// ---------------------------------------------------------------- moving

/** Moves them to another library of the same kind. Their files stay where they are. */
export async function move(http: Http, chosen: Picked[], from: string, to: string, run: Run): Promise<Outcome> {
  const got = await each(chosen, run, async (c) => { await moveTitle(http, c.show ? 'show' : 'item', c.id, { library: to }) })
  const undo = async () => {
    const back = await each(got.done, null, async (c) => { await moveTitle(http, c.show ? 'show' : 'item', c.id, { library: from }) })
    if (back.failed) throw back.why
  }
  return { done: got.done.length, failed: got.failed, why: got.why, ids: got.done.map((c) => c.id), ...(got.done.length ? { undo } : {}) }
}
