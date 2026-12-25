// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Where the addresses and menu rows that aren't pages of their own lead: old addresses, rows a module owns, and what
// is turned off for this person. Nothing is drawn here.

import type { ModuleMenu } from './moduleMenus'

/**
 * The rows of the SDK's menu that are a module's: each is filled by the installed module that declares an entry of that
 * name, and isn't there otherwise.
 */
export const MODULE_ROWS: Record<string, string> = {
  liveTv: 'channels',
  gaming: 'gaming',
  gamePcs: 'couch',
  gameSettings: 'games',
  controllers: 'controllers',
  wittyRigs: 'wittyrigs',
}

/** The modules that are on, each with the names of its views and the menu entries it declares. */
export type ModuleHere = { id: string; pages: string[]; menus?: ModuleMenu[] }

const NAME = /^[a-z0-9-]{1,64}$/

/** The address an entry opens: /m/ is a module's view, or its own server-drawn page and nobody else's. Nothing for a command. */
export const addressOf = (e: Pick<ModuleMenu, 'module' | 'run'>): string => {
  const at = e.run.view ?? e.run.page ?? ''
  return NAME.test(e.module) && NAME.test(at) ? `/m/${e.module}/${at}` : ''
}

const entries = (here: ModuleHere[]) => here.flatMap((m) => (m.menus ?? []).filter((e) => e.module === m.id))

/** The entry that fills this row, or nothing when no installed module declares one. */
export function moduleEntry(row: string, here: ModuleHere[]): ModuleMenu | undefined {
  const slot = MODULE_ROWS[row]
  return slot ? entries(here).find((e) => e.id === slot) : undefined
}

/** The address a module's row opens, or nothing when no installed module declares it. */
export function moduleAddress(row: string, here: ModuleHere[]): string {
  const found = moduleEntry(row, here)
  return found ? addressOf(found) : ''
}

export type ModuleRow = { id: string; group: 'server' | 'yours'; to: string; title: string; icon?: string; entry: ModuleMenu }

/**
 * Declared entries the SDK's menu has no row for, as rows to add: the admin menu's under Server, the others under
 * Yours. An entry that runs a command has no address (and fills no row of the SDK's). `add` entries are not rows.
 */
export function extraModuleRows(here: ModuleHere[], role: string): ModuleRow[] {
  const slots = new Set(Object.values(MODULE_ROWS))
  return entries(here)
    .filter((e) => (!slots.has(e.id) || !!e.run.command) && (e.menu === 'account' || e.menu === 'admin') && (role === 'admin' || (e.admin === false && e.menu !== 'admin')))
    .map((e) => ({ id: `${e.module}.${e.id}`, group: e.menu === 'admin' ? 'server' as const : 'yours' as const, to: addressOf(e), title: e.label, ...(e.icon ? { icon: e.icon } : {}), entry: e }))
    .filter((r) => r.to || r.entry.run.command)
}

// Old addresses of parts of Settings, by the module row that has their place now.
const OLD_MODULE: Record<string, string> = { channels: 'liveTv', gaming: 'gaming', emulators: 'gaming', couch: 'gamePcs', games: 'gameSettings', 'games-support': 'gameSettings', 'game-metadata': 'gameSettings', wittyrigs: 'wittyRigs', discs: 'gaming' }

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
