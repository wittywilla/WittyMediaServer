// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the Manage menu offers on a server-drawn page (manage.test.mjs): which title or library the page is about, as its
// document says, and which entries this account gets there. Pure. Anything not known gets nothing.

import type { Account, MyLimits } from '../api/client.generated'
import type { Node } from '../../sdui/screens.ts'
import { mayManage, mayShare, maySave } from '../edit/rules.ts'

export type About = { page: 'title'; id: string; kind: string } | { page: 'library'; id: string; kind: string }

export type ManageKey =
  | 'edit' | 'match' | 'refresh' | 'artwork' | 'canvas' | 'markers' | 'subtitles' | 'translations' | 'intros' | 'save' | 'share' | 'extras'
  | 'libraryRefresh' | 'scan' | 'bulk' | 'categories' | 'matches'

// The title pages that are about one film, show or episode (a disc or a home video is one of those).
const TITLES = ['movie', 'show', 'episode', 'video', 'disc']
// The libraries whose titles can be edited together and have categories made from genres.
const VIDEO_LIBRARIES = ['movies', 'shows', 'anime', 'discs', 'videos', 'commercials']

type PageFacts = { kind: string; params?: Record<string, string> }
type HeaderFacts = { itemId?: unknown; kind?: unknown } | undefined

/** `page` is the document's page, `header` its DetailHeader's props. null: the page doesn't say, so no menu. */
export function aboutPage(page: PageFacts, header: HeaderFacts, libraries: { id: string | number; type: string }[]): About | null {
  if (page.kind === 'library') {
    const lib = libraries.find((l) => String(l.id) === page.params?.library)
    return lib ? { page: 'library', id: String(lib.id), kind: lib.type } : null
  }
  if (page.kind !== 'detail') return null
  const kind = typeof header?.kind === 'string' ? header.kind : ''
  if (!TITLES.includes(kind)) return null
  const show = page.params?.show
  const id = (typeof header?.itemId === 'string' && header.itemId) || page.params?.item || (show ? 'show-' + show.replace(/^show-/, '') : '')
  return id ? { page: 'title', id, kind } : null
}

/** Where an album's page of a library of audiobooks goes: the book's own, by its first chapter; null on any other page. */
export function bookOf(doc: { page: PageFacts; root: Node }, libraries: { id: string | number; type: string }[]): string | null {
  const lib = doc.page.params?.library
  if (doc.page.kind !== 'detail' || !lib || libraries.find((l) => String(l.id) === lib)?.type !== 'audiobooks') return null
  const first = firstRow(doc.root)
  return first ? '/listen/' + encodeURIComponent(first) : null
}

/** The title of the first row of a page's list of tracks: its node is named <list>:<title>. */
function firstRow(n: Node): string | null {
  if (n.type === 'TrackList' && n.children?.[0]) return /:(\d+)$/.exec(n.children[0].id)?.[1] ?? null
  for (const c of n.children ?? []) { const got = firstRow(c); if (got) return got }
  return null
}

/** What links to people without an account depend on; undefined while not known, which is the same as may not. */
export type Sharing = { linksOn?: boolean; limits?: MyLimits | null }

/** The entries, in groups that the menu separates. */
export function manageEntries(about: About | null, me: Pick<Account, 'role'> | null | undefined, sharing: Sharing = {}): ManageKey[][] {
  if (!about) return []
  const groups: ManageKey[][] = []
  if (about.page === 'library') {
    if (mayManage(me)) groups.push(['matches', 'libraryRefresh', 'scan', ...(VIDEO_LIBRARIES.includes(about.kind) ? ['bulk', 'categories'] as const : [])])
    return groups
  }
  const mine: ManageKey[] = []
  if (maySave(me)) mine.push('save')
  if (mayShare(me, sharing.linksOn, sharing.limits)) mine.push('share')
  // Looking at what else there is goes with having a list of one's own: an account that isn't a guest's.
  if (maySave(me)) mine.push('extras')
  if (mine.length) groups.push(mine)
  if (mayManage(me)) {
    // Subtitles belong to one video: not to a whole show, and a disc has its own.
    const subtitles = about.kind === 'show' || about.kind === 'disc' ? [] : ['subtitles'] as const
    const translations = ['movie', 'video', 'episode', 'disc', 'show'].includes(about.kind) ? ['translations'] as const : []
    groups.push(['edit', 'match', 'refresh', 'artwork', ...(about.kind === 'show' ? ['markers', 'intros'] as const : ['canvas', 'markers'] as const), ...subtitles, ...translations])
  }
  return groups
}
