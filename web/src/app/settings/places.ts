// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Where the addresses and menu rows that aren't pages of their own lead: old addresses, rows a module owns, and what
// is turned off for this person. Nothing is drawn here.

/** A menu row a module owns: the module, and the name of its page where it has one. */
export const MODULE_ROWS: Record<string, { module: string; page: string }> = {
  liveTv: { module: 'wittytuner', page: 'channels' },
  gaming: { module: 'wittyplay', page: 'gaming' },
  gamePcs: { module: 'wittyplay', page: 'couch' },
  gameSettings: { module: 'wittyplay', page: 'games' },
  controllers: { module: 'wittyplay', page: 'controllers' },
  wittyRigs: { module: 'wittyrigs', page: 'wittyrigs' },
}

/** The modules that are on, each with the names of the pages it brings. */
export type ModuleHere = { id: string; pages: string[] }

/** The address a module's row opens, or nothing when the module isn't here. */
export function moduleAddress(row: string, here: ModuleHere[]): string {
  const want = MODULE_ROWS[row]
  const found = want && here.find((m) => m.id === want.module)
  if (!want || !found) return ''
  return found.pages.includes(want.page) ? `/m/${found.id}/${want.page}` : `/settings/module-settings/${found.id}#${row}`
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
export type Allowed = { games: boolean; sharing: boolean; watchParties: boolean; remoteControl: boolean }

/**
 * The features whose rows are hidden. An administrator keeps the Share links row when links are off, since the page is
 * where they are turned on again. What isn't known yet hides nothing: the pages themselves say no.
 */
export function offFor(role: string, features: Allowed | undefined, shareLinks: boolean | undefined): string[] {
  const off: string[] = []
  if (features && !features.games) off.push('games')
  if (role !== 'admin' && (shareLinks === false || (features && !features.sharing))) off.push('sharing')
  if (features && !features.watchParties) off.push('syncplay')
  if (features && !features.remoteControl) off.push('remoteControl')
  return off
}
