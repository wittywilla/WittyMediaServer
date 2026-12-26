// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// TV mode's rules with nothing from the page, so they are tested here (rules.test.mjs): how much of each screen a
// television offers, the address it gives for a phone, and what Back and the shoulder buttons do in the server's menu.

import { TV_LEVELS, type TvLevel, type TvScreen } from '../../sdui/tvLevels.ts'
import type { MenuEntry } from '../../sdui/screens.ts'

// ---- how much of a screen

/** Whether an address fits a pattern: ":name" is one part of it, "*" at the end is the rest, or nothing. */
export function fits(pattern: string, path: string): boolean {
  const want = pattern.split('/').filter(Boolean), got = path.split('/').filter(Boolean)
  for (let i = 0; i < want.length; i++) {
    if (want[i] === '*' && i === want.length - 1) return true
    if (i >= got.length || (!want[i].startsWith(':') && want[i] !== got[i])) return false
  }
  return got.length === want.length
}

// Settings pages this app names differently from the table, by the row each is under there.
const SAME_AS: Record<string, string> = {
  '/settings/people': 'settings.users',
  '/settings/port': 'settings.network',
  '/settings/restore': 'settings.backup',
  '/settings/matches': 'fix-matches',
  '/settings/library-health': 'settings.health',
}

// Rows of the server's table (tvmode/tvlevels.json) that the copied SDK table doesn't have yet.
const MORE: TvScreen[] = [
  { id: 'settings.tuners', path: '/settings/tuners/*', level: 'desktopOnly', title: 'Tuners', summary: 'channels' },
  { id: 'tv.channel-editor', path: '/tv/channels/:id', level: 'desktopOnly', title: 'Channel editor', summary: 'channels' },
  { id: 'tv.channels', path: '/tv/channels', level: 'view', title: 'WittyTV channels', summary: 'channels' },
  { id: 'design', path: '/design/*', level: 'desktopOnly', title: 'Design review' },
  { id: 'wittyplay.libraries', path: '/wittyplay/settings/libraries', level: 'desktopOnly', title: 'Game libraries', summary: 'libraries' },
]

/** The table's row for an address; null where a television has the whole screen. The first that fits wins, as on the server. */
export function screenFor(path: string): TvScreen | null {
  const clean = path.split(/[?#]/)[0].replace(/(.)\/+$/, '$1')
  // One module's page has a person's own choices, so a television has all of it; the manager's parts stay away there.
  if (/^\/settings\/modules\/(?!(?:store|stores|history|running)(?:\/|$))[^/]+$/.test(clean)) return null
  const row = SAME_AS[clean]
  const is = (s: TvScreen) => (row ? s.id === row : fits(s.path, clean))
  return TV_LEVELS.screens.find(is) ?? MORE.find(is) ?? null
}

export const partOf = (id: string) => TV_LEVELS.parts.find((p) => p.id === id) ?? null
export const partLevel = (id: string): TvLevel => partOf(id)?.level ?? 'full'

/** The address to open a page at on another device. This one's may be localhost, which only it can open: then the
 * server's first address on the home network. What says this device is a television (?tv=, ?client=) stays here. */
export function addressFor(origin: string, path: string, home: string[]): string {
  let host = ''
  try { host = new URL(origin).hostname } catch { /* not an address */ }
  const own = !host || host === 'localhost' || host.endsWith('.localhost') || host.startsWith('127.') || host === '[::1]'
  const at = new URL(path, 'http://x')
  for (const own of ['tv', 'client']) at.searchParams.delete(own)
  return ((own && home[0]) || origin).replace(/\/+$/, '') + at.pathname + at.search
}

// ---- the menu

/** How many of the menu's own entries fit in one row at television size beside the name, More, Search and You. */
export const BAR_MAX = 4
const APART = (e: Pick<MenuEntry, 'id' | 'page' | 'screen'>) => e.id === 'search' || e.page === 'search' || e.id === 'you' || e.id === 'profile' || e.screen === 'profiles'
/** A television's menu with at most BAR_MAX entries in its bar: the rest wait behind More, in the server's order. A menu
 * that scrolls instead keeps them all. Search and You have their own places and don't count. */
export function tvMenu<M extends { items: MenuEntry[]; overflow?: string }>(menu: M): M {
  if (menu.overflow === 'scroll') return menu
  let n = 0
  const items = menu.items.map((e) => (e.placement === 'primary' && !APART(e) && ++n > BAR_MAX ? { ...e, placement: 'more' } : e))
  return n > BAR_MAX ? { ...menu, items } : menu
}

export type Tab = { id: string; path: string }
/** The menu's entries that are places a television goes to; signing out isn't one. */
export const tabsOf = (items: Pick<MenuEntry, 'id' | 'route'>[]): Tab[] =>
  items.filter((e) => e.route.startsWith('/') && e.route !== '/sign-out').map((e) => ({ id: e.id, path: e.route }))

const tidy = (path: string) => path.replace(/(.)\/+$/, '$1')
/** The entry whose own first screen this address is; null for a screen opened from one. */
export const tabAt = (tabs: Tab[], pathname: string): Tab | null => tabs.find((t) => tidy(t.path.split('?')[0]) === tidy(pathname)) ?? null

/** The entry beside this one; null at either end, which doesn't wrap round. */
export function beside(tabs: Tab[], from: Tab, step: -1 | 1): Tab | null {
  const i = tabs.findIndex((t) => t.id === from.id)
  return i < 0 ? null : tabs[i + step] ?? null
}

/** What Back does: closes a list the menu has open; goes back from a screen opened from a tab; goes up to the menu from
 * inside a tab; from the menu goes to the first tab; and from there, out to whatever is around the page. */
export type Back = 'close' | 'history' | 'menu' | 'first' | 'leave'
export function backFrom(at: { list: boolean; tab: Tab | null; inMenu: boolean; first: Tab | undefined }): Back {
  if (at.list) return 'close'
  if (!at.tab) return 'history'
  if (!at.inMenu) return 'menu'
  return at.tab.id === at.first?.id ? 'leave' : 'first'
}

/** Where focus was on a page: what the control says it is, and its place among the page's controls. */
export type Spot = { sig: string; at: number }
/** The control a spot names, in the page as it is now: the one that says the same nearest its old place; -1 if none does. */
export function findSpot(sigs: string[], spot: Spot): number {
  let best = -1
  sigs.forEach((s, i) => { if (s === spot.sig && (best < 0 || Math.abs(i - spot.at) < Math.abs(best - spot.at))) best = i })
  return best
}

export type Key = 'back' | 'before' | 'after' | null
/** The remote's keys beside the arrows and OK. Back comes as a name, or on some televisions only as a number (461, 10009). */
export function keyOf(e: { key: string; keyCode?: number; ctrlKey?: boolean }, typing: boolean): Key {
  // A pad's shoulder buttons come as Ctrl+[ and Ctrl+] (ui/gamepad.ts).
  if (e.ctrlKey) return typing ? null : e.key === '[' ? 'before' : e.key === ']' ? 'after' : null
  if (['Escape', 'GoBack', 'BrowserBack'].includes(e.key) || e.keyCode === 461 || e.keyCode === 10009) return 'back'
  if (typing) return null
  return e.key === 'Backspace' ? 'back' : e.key === 'PageUp' ? 'before' : e.key === 'PageDown' ? 'after' : null
}
