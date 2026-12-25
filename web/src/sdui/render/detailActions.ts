// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A film's, a show's and an episode's actions, as the earlier app drew them: Play, at most three icon actions with
// their names under them, and ONE "…" menu with all the rest, the app's own (Play on…, Watch party, managing) included.

import { useSyncExternalStore, type ReactNode } from 'react'
import type { ActionButton } from '../screens'

/** The titles whose header is drawn this way. Albums, books, discs and people keep the page's own order (menuAfter). */
const TITLE_KINDS = ['movie', 'show', 'season', 'episode', 'video', 'disc', 'collection']
export const titleBar = (kind: string | undefined): boolean => TITLE_KINDS.includes(kind ?? '')

/** The actions that stand beside Play, in this order, by the id the server gives them. Everything else is in "…". */
export const BESIDE_PLAY = ['watchLater', 'watched', 'share']
/** The order inside "…" of the ones known; the others follow in the page's order. */
export const menuPlace = (id: string): number => { const n = MENU_FIRST.indexOf(id); return n < 0 ? MENU_FIRST.length : n }
const MENU_FIRST = ['restart', 'playOn', 'watchParty', 'download']

export function splitActions(buttons: ActionButton[], kind?: string): { main: ActionButton | undefined; beside: ActionButton[]; rest: ActionButton[] } {
  const main = buttons.find((b) => b.primary) ?? buttons.find((b) => b.id === 'play')
  const others = buttons.filter((b) => b !== main)
  // A collection is played in order or shuffled: both stay out.
  const beside = (kind === 'collection' ? ['shuffle', ...BESIDE_PLAY] : BESIDE_PLAY).flatMap((id) => others.filter((b) => b.id === id))
  const rest = others.filter((b) => !beside.includes(b))
  return { main, beside, rest }
}

/** The server's entries that lead where one of the app's own does, by the server's id: only the app's is shown, as it opens over the page. */
const SAME: Record<string, string> = {
  edit: 'manage-edit', fixMatch: 'manage-match', markers: 'manage-markers', canvas: 'manage-canvas', findIntros: 'manage-intros', versions: 'manage-extras',
}
// What only an administrator has, about the title's upkeep: under a line of its own, last.
const UPKEEP = ['collection-delete', 'manage-edit', 'manage-match', 'manage-refresh', 'manage-artwork', 'manage-canvas', 'manage-markers', 'manage-intros', 'edit', 'fixMatch', 'markers', 'canvas', 'findIntros', 'scan']

/** The server's Download names a screen of the app's own. The app offers it itself where it can (src/app/kept); anywhere
 *  else it would lead nowhere, so it isn't drawn. */
export const appsOwn = (b: Pick<ActionButton, 'action'>): boolean => b.action?.type === 'native' && b.action.to === 'download'

/** One "…" menu of the server's entries (`rest`) and the app's (`own`): each thing once, in three groups. `beside` are
 *  the ids of the buttons that stand beside Play, which the menu doesn't repeat. */
export function menuOf<T extends { key: string }>(rest: T[], own: T[], beside: string[]): T[][] {
  const mine = new Set(own.map((o) => o.key))
  const all = [
    ...rest.filter((e) => !mine.has(SAME[e.key] ?? '')),
    ...own.filter((o) => !beside.includes(o.key.replace(/^manage-/, ''))),
  ].map((e, n) => ({ e, n, at: menuPlace(e.key) }))
  all.sort((x, y) => x.at - y.at || x.n - y.n)
  const groups: T[][] = [[], [], []]
  for (const { e, at } of all) groups[UPKEEP.includes(e.key) ? 2 : at < MENU_FIRST.length ? 0 : 1].push(e)
  return groups.filter((g) => g.length)
}

/** One of the app's own entries in a title's "…" menu. */
export type OwnAction = { key: string; label: string; icon?: ReactNode; to?: string; onSelect?: () => void; danger?: boolean; dialog?: boolean }

// What the app adds to the title on screen, by who adds it ("extras": Play on… and Watch party; "manage": the page's
// administration). One title's header is on screen at a time; a part takes its entries away when it leaves.
let own: Record<string, OwnAction[]> = {}
let flat: OwnAction[] = []
const heard = new Set<() => void>()
export function offerTitleActions(from: string, list: OwnAction[]): void {
  if (!list.length && !own[from]?.length) return
  own = { ...own, [from]: list }
  flat = Object.keys(own).sort().flatMap((k) => own[k])
  heard.forEach((f) => f())
}
const listen = (f: () => void) => { heard.add(f); return () => { heard.delete(f) } }
const none: OwnAction[] = []
export const useTitleActions = (on: boolean): OwnAction[] => useSyncExternalStore(listen, () => (on ? flat : none), () => none)
