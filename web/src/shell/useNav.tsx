// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useMemo, useState, useSyncExternalStore, type ReactNode } from 'react'
import { api, getToken, serverBase } from '../api'
import { tx } from '../i18n'
import { IconChart, IconHome, IconLibrary, IconPlug, IconTv, libIcon } from '../icons'
import { useModulePages } from '../moduleBundles'
import { setOwnerNavStyle } from '../navPrefs'
import { deletePersonal, fetchNavigation, getPersonal, keptNavigation, navPersonal, onChange, onPreview, putPersonal } from '../sdui/client'
import type { Device } from '../sdui/device'
import { sduiIcon } from '../sdui/render/icons'
import type { ExperienceChoice, Menu, Personal } from '../sdui/answers'
import type { Shell } from '../sdui/screens'
import { useDevice } from '../sdui/useSdui'
import { VersionError } from '../sdui/version'
import { useApp } from '../state'
import { useUserPref } from '../ui/userPrefs'
import type { NavItem, NavPrefs } from './navModel'
import { foldGames } from './navModel'

// Entries are translated here, once, so every place that draws the menu shows them in the app's language:
// words from the server, a module's page title and the tk('Games') navModel folds game entries into. A
// library's entry keeps its name as the owner gave it.
const isLibraryEntry = (id: string) => /^lib[:-]/.test(id)
const sayEntry = (it: NavItem): NavItem => (isLibraryEntry(it.id) ? it : { ...it, label: tx(it.label) })

// The main menu. The server says what is in it, in what order, for this profile on this
// device (GET /sdui/navigation), and keeps each profile's own order and hidden entries
// (docs/SDUI.md, "Navigation"). The shell draws it: the side menu, the bar along the top,
// a phone's bar at the bottom, a TV's top menu.

// ---------------------------------------------------------------- the server's menu, kept once for every part of the shell

type Kept = { key: string; nav: Menu | null; personal: Personal | null }
let kept: Kept = { key: '', nav: null, personal: null }
const listeners = new Set<() => void>()
const tell = () => listeners.forEach((l) => l())
const subscribe = (l: () => void) => { listeners.add(l); return () => { listeners.delete(l) } }
let loading = ''
let loadedAt = 0

// load: the menu asked for once however many parts of the shell want it (the side menu,
// the top bar, a phone's bar all mount together); again when something changed, or when
// it was last asked for more than a minute ago.
function load(device: Device, key: string, again = false) {
  if (loading === key && !again && Date.now() - loadedAt < 60_000) return
  loading = key
  loadedAt = Date.now()
  fetchNavigation(device).then(async (nav) => {
    if (loading !== key) return
    kept = { key, nav, personal: kept.key === key ? kept.personal : null }
    tell()
    // The stored arrangement itself places the entries only this app has (below).
    if (nav.personal?.editable) {
      const p = await getPersonal(navPersonal()).then((r) => r.personal || {}).catch(() => null)
      if (loading === key && p) { kept = { ...kept, personal: p }; tell() }
    }
  }).catch((e) => {
    // The menu as it was stays, unless the server now has another version of it: the pages say so (render/UpdateScreen.tsx).
    if (e instanceof VersionError && loading === key) { kept = { key, nav: null, personal: null }; tell() }
  })
}

// useServerNav: the server's menu for this device; null until it has arrived.
export function useServerNav(): { nav: Menu | null; personal: Personal | null; device: Device } {
  const device = useDevice()
  const { user } = useApp()
  const key = user ? [serverBase(), getToken(), device.formFactor, device.platform].join(' ') : ''
  const state = useSyncExternalStore(subscribe, () => kept)
  useEffect(() => {
    if (!key) return
    if (kept.key !== key) { const had = keptNavigation(device); kept = { key, nav: had, personal: null }; tell() }
    load(device, key)
    const again = () => load(device, key, true)
    const offChange = onChange(again), offPreview = onPreview(again)
    return () => { offChange(); offPreview() }
  }, [key]) // eslint-disable-line react-hooks/exhaustive-deps
  return { nav: state.key === key ? state.nav : null, personal: state.key === key ? state.personal : null, device }
}

// The entries only this app has, which a server's menu doesn't know: the pages modules add to
// the main menu.
function useOwnEntries(): NavItem[] {
  const modulePages = useModulePages()
  return useMemo(() => {
    const list: NavItem[] = []
    for (const p of modulePages) {
      if (p.where === 'main') list.push({ id: `m:${p.module}:${p.id}`, label: p.title, to: `/m/${p.module}/${p.id}`, kind: 'module:' + (p.icon ?? '') })
    }
    return list
  }, [modulePages])
}

function placeOwn(server: NavItem[], own: NavItem[], personal: Personal | null): NavItem[] {
  const hidden = new Set(personal?.hidden || [])
  const routes = new Set(server.map((s) => s.to))
  const extra = own.filter((o) => !hidden.has(o.id) && !routes.has(o.to))
  if (!extra.length) return server
  const order = personal?.order || []
  const out = [...server]
  // Before Settings, or where the profile's own order has it.
  for (const e of extra) {
    const at = order.indexOf(e.id)
    let to = out.findIndex((x) => x.screen === 'settings' || x.screen === 'profiles')
    if (to < 0) to = out.length
    if (at >= 0) {
      const after = order.slice(0, at).reverse().map((id) => out.findIndex((x) => x.id === id)).find((i) => i >= 0)
      const before = order.slice(at + 1).map((id) => out.findIndex((x) => x.id === id)).find((i) => i >= 0)
      if (after !== undefined) to = after + 1; else if (before !== undefined) to = before
    }
    out.splice(to, 0, e)
  }
  return out
}

export type MenuState = {
  // Everything in the menu, in order, hidden entries gone.
  all: NavItem[]
  // What the side menu and the top bar list: without Search, You and Settings, which the
  // shell has its own places for.
  items: NavItem[]
  // The arrangement list: every entry the profile could have, hidden ones marked.
  rows: { id: string; title: string; hidden: boolean; fixed: boolean; item?: NavItem }[]
  editable: boolean
  // How the server says to draw the app's frame on this device, and the layouts this profile
  // may choose here (docs/SDUI.md, "Layout options"); absent until the menu has arrived.
  shell?: Shell
  experiences?: ExperienceChoice
  save: (order: string[], hidden: string[]) => Promise<void>
  reset: () => Promise<void>
}

// useMenu: the main menu for this profile on this device.
export function useMenu(): MenuState {
  const { libraries } = useApp()
  const srv = useServerNav()
  const own = useOwnEntries()
  return useMemo<MenuState>(() => {
    const kindOf = (id: string) => { const m = /^lib-(\d+)$/.exec(id); return m ? libraries.find((l) => String(l.id) === m[1])?.type : undefined }
    // A module's own menu entry (Books, Photos) is dropped when the library of that name is already in the menu: one word, one place.
    const items = srv.nav?.items || []
    const labelled = new Set(items.filter((e) => e.id.startsWith('lib-')).map((e) => e.label.toLowerCase()))
    const fromServer: NavItem[] = items.filter((e) => e.id.startsWith('lib-') || !labelled.has(e.label.toLowerCase())).map((e) => ({ id: e.id, label: e.label, to: e.route, end: e.route === '/', kind: kindOf(e.id), icon: e.icon, placement: e.placement, screen: e.screen, drawer: e.drawer }))
    const all = placeOwn(foldGames(fromServer), own, srv.personal).map(sayEntry)
    const sections = srv.nav?.personal?.sections || []
    const ownHidden = new Set(srv.personal?.hidden || [])
    const known = new Set(sections.map((s) => s.id))
    const rows = [
      ...sections.map((s) => ({ id: s.id, title: isLibraryEntry(s.id) ? s.title : tx(s.title), hidden: !!s.hidden, fixed: s.id === 'settings' || fromServer.find((x) => x.id === s.id)?.screen === 'settings', item: all.find((x) => x.id === s.id) })),
      ...own.filter((o) => !known.has(o.id)).map((o) => ({ id: o.id, title: tx(o.label), hidden: ownHidden.has(o.id), fixed: false, item: o })),
    ]
    // The profile's order places this app's own entries among the server's.
    const order = srv.personal?.order || []
    if (order.length) {
      const pos = new Map(order.map((id, i) => [id, i]))
      const base = new Map(rows.map((r, i) => [r.id, i]))
      rows.sort((a, b) => (pos.get(a.id) ?? order.length + base.get(a.id)!) - (pos.get(b.id) ?? order.length + base.get(b.id)!))
    }
    return {
      all, rows, shell: srv.nav?.shell, experiences: srv.nav?.experiences,
      items: all.filter((it) => it.screen !== 'settings' && it.screen !== 'profiles' && it.id !== 'search' && it.to !== '/search'),
      editable: !!srv.nav?.personal?.editable,
      save: async (o, h) => { kept = { ...kept, personal: { order: o, hidden: h } }; await putPersonal(navPersonal(), { order: o, hidden: h.filter((id) => id !== 'settings') }) },
      reset: async () => { kept = { ...kept, personal: {} }; await deletePersonal(navPersonal()) },
    }
  }, [srv.nav, srv.personal, own, libraries]) // eslint-disable-line react-hooks/exhaustive-deps
}

// useNavItems: what the side menu and the top bar list, in order.
export function useNavItems(): NavItem[] {
  return useMenu().items
}

export function navIcon(item: NavItem): ReactNode {
  if (item.kind?.startsWith('module:')) return item.kind === 'module:chart' ? <IconChart /> : <IconPlug />
  // A library keeps the icon of its kind, as everywhere else in the app.
  if (item.kind && /^lib[:-]/.test(item.id)) return libIcon(item.kind)
  if (item.icon) { const drawn = sduiIcon(item.icon); if (drawn) return drawn }
  switch (item.id) {
    case 'home': return <IconHome />
    case 'tv': return <IconTv />
    case 'collections': return <IconLibrary />
    default: return libIcon(item.kind || '')
  }
}

// ---------------------------------------------------------------- how the menu looks on this profile's devices

// The owner's choices, for anyone who hasn't made their own. Asked for once.
let ownerPrefs: NavPrefs = {}
let ownerAsked: Promise<NavPrefs> | null = null
const ownerListeners = new Set<(p: NavPrefs) => void>()

function askOwner() {
  ownerAsked ||= api.get<{ navDefault?: string }>('/prefs').then((r) => {
    try { ownerPrefs = r.navDefault ? JSON.parse(r.navDefault) as NavPrefs : {} } catch { ownerPrefs = {} }
    setOwnerNavStyle(ownerPrefs.style)
    return ownerPrefs
  }).catch(() => ownerPrefs)
  return ownerAsked
}

export function setOwnerNavPrefs(p: NavPrefs) {
  ownerPrefs = p
  setOwnerNavStyle(p.style)
  ownerListeners.forEach((l) => l(p))
}

function useOwnerPrefs(): NavPrefs {
  const [owner, setOwner] = useState<NavPrefs>(ownerPrefs)
  useEffect(() => {
    let live = true
    askOwner().then((p) => { if (live) setOwner(p) })
    ownerListeners.add(setOwner)
    return () => { live = false; ownerListeners.delete(setOwner) }
  }, [])
  return owner
}

const LOOK: (keyof NavPrefs)[] = ['grouped', 'groups', 'overflow', 'collapse', 'style']
const lookOf = (p: NavPrefs | null | undefined): NavPrefs => {
  const out: NavPrefs = {}
  if (p) for (const k of LOOK) if (p[k] !== undefined) (out as Record<string, unknown>)[k] = p[k]
  return out
}

// useNavPrefs: how the menu is drawn (grouped or not, what a full bar does, what a
// folded side menu leaves): `prefs` is the choice in force, someone's own or else the
// owner's. Which entries, in what order, is not here: that is the profile's arrangement on
// the server (useMenu), the one place for it.
export function useNavPrefs() {
  const [look, setLook] = useUserPref<NavPrefs | null>('navLook', null)
  const owner = useOwnerPrefs()
  return { prefs: look || lookOf(owner), mine: look, owner: lookOf(owner), setMine: (p: NavPrefs | null) => setLook(p ? lookOf(p) : null) }
}

export function useMedia(query: string) {
  const [on, setOn] = useState(() => window.matchMedia(query).matches)
  useEffect(() => {
    const mq = window.matchMedia(query)
    const change = () => setOn(mq.matches)
    change()
    mq.addEventListener('change', change)
    return () => mq.removeEventListener('change', change)
  }, [query])
  return on
}
