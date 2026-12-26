// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Where the addresses and menu rows that aren't pages of their own lead: old addresses, rows a module owns, and what
// is turned off for this person. Nothing is drawn here.

import { placeOf } from '../shared/settings/inside.ts'
import type { ModuleMenu } from './moduleMenus'

// The one place for modules is the menu's Modules group: a row for each installed module that has settings or pages.
// A page belongs to the module the server names as declaring its menu entry, and its settings are the ones served
// under its id. Nothing here names a module.

/** A module as the server tells of it. `pages`: its views that are pages. `sets`: what its settings are called. */
export type ModuleHere = { id: string; name: string; summary: string; version: string; off?: boolean; pages: { name: string; title: string }[]; menus: ModuleMenu[]; sets: string[] }

/** One of a module's own pages, or a command of its own (`to` is then empty). */
export type ModuleLink = { key: string; to: string; title: string; slot: string; entry?: ModuleMenu }

export const moduleHome = (id: string): string => '/settings/modules/' + encodeURIComponent(id)

/**
 * A module's own pages and commands, for this person. `add` entries are no pages. Someone who is no administrator has
 * the account menu's, where they are not only an administrator's. Games' pages are not for who has games turned off.
 */
export function moduleLinks(m: ModuleHere, role: string, off: string[] = []): ModuleLink[] {
  const admin = role === 'admin'
  const out: ModuleLink[] = []
  for (const e of m.menus) {
    if (e.module !== m.id || !(e.menu === 'account' || (e.menu === 'admin' && admin)) || (!admin && e.admin !== false)) continue
    if (off.includes('games') && (e.id === 'games' || e.id === 'controllers')) continue
    const to = e.run.command ? '' : placeOf(e)
    if ((to || e.run.command) && !out.some((l) => to && l.to === to)) out.push({ key: e.id, to, title: e.label, slot: e.id, entry: e })
  }
  // An administrator also has the pages no menu entry leads to.
  if (admin) for (const v of m.pages) {
    const to = placeOf({ module: m.id, menu: 'admin', run: { view: v.name } })
    if (to && !out.some((l) => l.to === to)) out.push({ key: 'view-' + v.name, to, title: v.title, slot: '' })
  }
  return out
}

/** The modules with a row: those with something to set or a page of their own, by name. */
export const moduleRows = (here: ModuleHere[], role: string, off: string[] = []): ModuleHere[] =>
  here.filter((m) => m.sets.length > 0 || moduleLinks(m, role, off).length > 0).sort((a, b) => a.name.localeCompare(b.name))

/** The module whose page or one of whose own pages an address is, the nearest first. */
export function moduleAt(pathname: string, here: ModuleHere[], role: string): string {
  const under = (to: string) => !!to && (pathname === to || pathname.startsWith(to + '/'))
  const home = here.find((m) => under(moduleHome(m.id)))
  if (home) return home.id
  let best = '', long = 0
  for (const m of here) for (const l of moduleLinks(m, role)) if (under(l.to) && l.to.length > long) { best = m.id; long = l.to.length }
  return best
}

/** The address of the page a module declares under this name, or nothing when no installed module does. */
export function moduleAddress(slot: string, here: ModuleHere[]): string {
  const found = here.flatMap((m) => m.menus.filter((e) => e.module === m.id)).find((e) => e.id === slot)
  return found ? placeOf(found) : ''
}

// Old addresses of parts of Settings, by the name of the module entry that has their place now.
const OLD_MODULE: Record<string, string> = { channels: 'channels', gaming: 'gaming', emulators: 'gaming', couch: 'couch', games: 'games', 'games-support': 'games', 'game-metadata': 'games', wittyrigs: 'wittyrigs', discs: 'gaming' }

/** Addresses of the settings menu (the SDK's, the same in every app) that are a page of their own here. */
export const MOVED: Record<string, string> = { '/settings/appearance#name': '/settings/name-and-logo' }

const PARTS: Record<string, string> = {
  server: '/settings/metadata',
  health: '/settings/library-health',
  'metadata-files': '/settings/repair?tab=files',
  theme: '/settings/appearance#theme', themes: '/settings/appearance#theme', look: '/settings/appearance#theme', looks: '/settings/appearance#theme',
  colours: '/settings/appearance#colours', colors: '/settings/appearance#colours',
  wittytv: '/settings/appearance#wittytv', 'tv-look': '/settings/appearance#wittytv',
}

/**
 * Where an address under /settings that is no page goes. `rest` is what follows /settings/. People are the fallback,
 * as in the old app: an administrator goes to Libraries, a kid or a guest to their own account.
 */
export function redirect(rest: string, hash: string, role: string, here: ModuleHere[] | undefined): string | undefined {
  const [slug, ...below] = rest.split('/')
  const adult = role === 'admin' || role === 'adult'
  // A page with an address elsewhere, once opened inside Settings.
  if (slug === 'open') return below.length && below.every((p) => p && p !== '.' && p !== '..') ? '/' + below.join('/') : '/settings'
  if (slug === 'module-settings') return below[0] ? '/settings/modules/' + below[0] : role === 'admin' ? '/settings/modules' : '/settings'
  if (slug === 'users') return !adult || hash === '#your-account' ? '/settings/account' : '/settings/people'
  if (Object.hasOwn(PARTS, slug)) return PARTS[slug]
  if (Object.hasOwn(OLD_MODULE, slug)) {
    // Not known yet: wait rather than send someone somewhere else.
    if (!here) return undefined
    const at = moduleAddress(OLD_MODULE[slug], here)
    if (at) return at
    return role === 'admin' ? '/settings/modules' : '/settings'
  }
  return role === 'admin' ? '/settings/libraries' : adult ? '/settings/people' : '/settings/account'
}

/** What this person may do, as far as the rows of the menu care. */
export type Allowed = { games: boolean; sharing: boolean; watchParties: boolean; remoteControl: boolean; activity: boolean; downloads?: boolean; away?: boolean }

/**
 * The features whose rows are hidden. An administrator keeps the Share links row when links are off, since the page is
 * where they are turned on again. What isn't known yet hides nothing: the pages themselves say no.
 */
export function offFor(role: string, features: Allowed | undefined, shareLinks: boolean | undefined): string[] {
  const off: string[] = []
  if (features && !features.games) off.push('games')
  // One's own history and year: an administrator has no limits of their own.
  if (role !== 'admin' && features && features.activity !== true) off.push('activity')
  if (role !== 'admin' && (shareLinks === false || (features && !features.sharing))) off.push('sharing')
  if (features && !features.watchParties) off.push('syncplay')
  if (features && !features.remoteControl) off.push('remoteControl')
  if (features?.downloads === false) off.push('downloads')
  // A child or guest kept to home has nothing to set up for away.
  if (role !== 'admin' && role !== 'adult' && features?.away === false) off.push('away')
  return off
}

/** Settings pages with nothing on them for this person, by slug: no row leads there, and search doesn't find them. */
export const hiddenPages = (off: string[]): string[] => [...(off.includes('activity') ? ['activity', 'year'] : []), ...(off.includes('away') ? ['p2p'] : [])]
