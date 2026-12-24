// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Which rows of the settings menu (the SDK's, sdui/settingsMenu.ts) this person sees here. A row is shown when every
// condition of it holds and this app can open it. Nothing is drawn here.

import { SETTINGS_MENU, type MenuGroup, type MenuRow } from '../../sdui/settingsMenu.ts'

/** What the conditions are judged by. `has`: abilities that are there (games, looks, remote…); `off`: features turned off. */
export type Facts = { role: string; has?: string[]; off?: string[] }

export function holds(cond: string, f: Facts): boolean {
  if (cond === 'admin') return f.role === 'admin'
  if (cond === 'adult') return f.role === 'admin' || f.role === 'adult'
  if (cond === 'notTv' || cond === 'twoStep') return true
  // A browser is no TV and no installed app, and is on one server.
  if (cond === 'tv' || cond === 'app' || cond === 'servers') return false
  if (cond.startsWith('notOff:')) return !(f.off || []).includes(cond.slice(7))
  return (f.has || []).includes(cond)
}

export type Shown = { row: MenuRow; to: string }
export type ShownGroup = { group: Pick<MenuGroup, 'id' | 'title'>; rows: Shown[] }

/** The menu for this person. `where` says the address a row opens in this app, or nothing when it can't be opened.
 * Of rows that open the very same place here, only the first is shown. */
export function menuFor(f: Facts, where: (row: MenuRow) => string, menu: MenuGroup[] = SETTINGS_MENU): ShownGroup[] {
  const seen = new Set<string>()
  const first = (to: string) => !!to && !seen.has(to) && !!seen.add(to)
  return menu.map((group) => ({
    group: { id: group.id, title: group.title },
    rows: group.rows.filter((row) => (row.when || []).every((c) => holds(c, f))).map((row) => ({ row, to: where(row) })).filter((x) => first(x.to)),
  })).filter((g) => g.rows.length)
}

/** The page of the app a row opens, by the row's own name first (a screen of the app's own), else by its address. */
export function ownSlug(row: MenuRow, byRow: Record<string, string>, slugs: Set<string>): string {
  if (byRow[row.id]) return byRow[row.id]
  const m = /^\/settings\/([a-z0-9-]+)(#.*)?$/.exec(row.path || '')
  return m && slugs.has(m[1]) ? m[1] : ''
}

/** Whether a row is the one open now. Rows that share a page are told apart by the part after #; with none, the first is it. */
export function isOpen(to: string, pathname: string, hash: string, all: string[]): boolean {
  const [path, part = ''] = to.split('#')
  if (path !== pathname) {
    // A page under this one, such as one module's settings, unless it or a nearer one has a row of its own.
    const under = (p: string) => p.split('/').length > 2 && pathname.startsWith(p + '/')
    const near = all.map((x) => x.split('#')[0]).filter((p) => p === pathname || under(p)).sort((a, b) => b.length - a.length)[0]
    return !part && under(path) && near === path
  }
  if (hash.length > 1) return part ? '#' + part === hash : !all.some((x) => x === path + hash)
  return all.find((x) => x.split('#')[0] === path) === to
}
