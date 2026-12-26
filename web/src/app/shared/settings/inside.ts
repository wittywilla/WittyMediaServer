// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Every page a module or the server puts into the account or the admin menu is drawn inside Settings, with the menu
// beside it. Which pages those are is read from the menus, never listed here. A server-drawn page has the address
// /settings/m/<entry>, a page opened from it /settings/m/<entry>/<page>, a module's view /settings/v/<module>/<view>.
// Pure: nothing is drawn here.

import type { ModuleMenu } from '../../api/client.generated'

export type Entry = Pick<ModuleMenu, 'module' | 'menu' | 'run'>

const NAME = /^[a-z0-9-]{1,64}$/
const inside = (e: Entry) => e.menu === 'admin' || e.menu === 'account'
// A module's page is named after it, so that no module can send someone to another's.
const theirs = (module: string, page: string) => page === module || page.startsWith(module + '-')

/** The address an entry opens: /m/ is a module's view, or its own server-drawn page and nobody else's. Nothing for a command. */
export const addressOf = (e: Pick<ModuleMenu, 'module' | 'run'>): string => {
  const at = e.run.view ?? e.run.page ?? ''
  return NAME.test(e.module) && NAME.test(at) ? `/m/${e.module}/${at}` : ''
}

/** The same, for an entry wherever it is: one of the account or admin menu opens inside Settings. */
export function placeOf(e: Entry): string {
  if (!inside(e) || !NAME.test(e.module)) return addressOf(e)
  const { view, page } = e.run
  if (view) return NAME.test(view) ? `/settings/v/${e.module}/${view}` : ''
  return page && NAME.test(page) && theirs(e.module, page) ? `/settings/m/${page}` : addressOf(e)
}

/** The page under whose row a server page belongs, or nothing when it is no page of Settings'. A page belongs to the
 * entry with the longest name it is or begins with. The server's own admin/ pages are an administrator's. */
export function ownerOf(page: string, menus: Entry[], role: string): string {
  if (page.startsWith('admin/')) return role === 'admin' ? page : ''
  let best: Entry | undefined
  for (const e of menus) {
    const name = e.run.page
    if (name && theirs(e.module, name) && (page === name || page.startsWith(name + '-')) && name.length > (best?.run.page?.length ?? 0)) best = e
  }
  return best && inside(best) ? best.run.page! : ''
}

/** The address of a server page inside Settings, under the row of `root`. */
export const settingsAddress = (page: string, root: string, search = ''): string =>
  `/settings/m/${encodeURIComponent(root)}${page === root ? '' : '/' + encodeURIComponent(page)}${search}`

const decoded = (s: string): string => { try { return decodeURIComponent(s) } catch { return '' } }

/** The page an address inside Settings shows and the row it is under, or null. */
export function pageAt(pathname: string): { root: string; page: string } | null {
  const m = /^\/settings\/m\/([^/]+)(?:\/([^/]+))?\/?$/.exec(pathname)
  if (!m) return null
  const root = decoded(m[1]), page = m[2] ? decoded(m[2]) : root
  const ok = (p: string) => NAME.test(p) || /^admin\/[a-z0-9-]{1,64}$/.test(p)
  return ok(root) && ok(page) ? { root, page } : null
}

/** Where going from a page inside Settings leads: a page of the same module (or of the server's administration) stays
 * under the same row; the module's own main page, and anything else, is where it always was. */
export function keptInside(to: string, pathname: string): string {
  const at = pageAt(pathname)
  const m = at && /^\/page\/([^/?#]+)\/?([?#].*)?$/.exec(to)
  if (!at || !m) return to
  const page = decoded(m[1])
  const family = at.root.startsWith('admin/') ? page.startsWith('admin/') : page === at.root || page.startsWith(at.root.split('-')[0] + '-')
  return family ? settingsAddress(page, at.root, m[2] ?? '') : to
}
