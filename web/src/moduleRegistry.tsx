// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { Component, Suspense, useContext, useEffect, useLayoutEffect, useMemo, useState, useSyncExternalStore, type ComponentType, type ReactNode } from 'react'
import { Route, Routes } from 'react-router-dom'
import { api, getToken } from './api'
import { bundledModule } from './moduleBundles'
import { ModuleMissing } from './components/ModuleMissing'
import { CardRouteContext } from './sdui/render/cardRoute'
import { GameArtContext, type GameArtApi, type GameArtArgs } from './sdui/render/glyphs'

// What modules add to the web app (docs/MODULES-API5.md, "The web part"). A module's
// integration.json says what it claims: its routes and frames, its cards, players, readers,
// Settings sections, setup steps and menu folding. The server sends that with the bundle list
// (GET /modules/web, `integration`), so the app knows before any of the module's code loads.
// The bundle's register(host) export hands over the components when they are first needed.
//
// While a module isn't in use, nothing here claims anything: what it would draw is missing, and
// says which module draws it (ModuleMissing).

export type WebRoute = { path: string; frame: 'fullscreen' | 'app' | 'tv' }
export type SettingsTab = { id: string; label: string; admin?: boolean; after?: string; search?: string[]; launch?: string; hidden?: boolean }
export type WebPart = {
  routes?: WebRoute[]
  takeover?: { libraryKind: string; route: string }[]
  cards?: { mediaKind: string; art?: boolean; detail?: boolean; link?: boolean }[]
  players?: { mediaKind: string }[]
  readers?: { format: string }[]
  settings?: SettingsTab[]
  setup?: { id: string; after?: string }[]
  navFold?: { libraryKind: string; into: string }[]
}
type Bundle = { id: string; version: string; api: number; integration?: WebPart }

/** What a card hook draws: as GameArtContext's, for any media kind. */
export type CardArgs = GameArtArgs & { kind: string }
export type CardParts = {
  /** Wraps the app's frame and provides the card contexts itself (GameArtContext, CardRouteContext). */
  Provider?: ComponentType<{ children: ReactNode }>
  art?: (a: CardArgs) => ReactNode | null
  detail?: (a: CardArgs) => ReactNode
  cover?: (a: CardArgs) => ReactNode
  /** Where a card's link goes instead of where the server says. */
  link?: (to: string) => string
}

/** What a bundle's register(host) returns. Every key is optional; what it hands over must be
 * what its integration.json claims, and anything else is ignored. */
export type Registration = {
  routes?: Record<string, ComponentType<RouteProps>>
  cards?: Record<string, CardParts>
  /** The player for a media kind it claims (players): given the item and the player's address
   * parameters, as the app's own player had them. */
  players?: Record<string, ComponentType<PlayerProps>>
  readers?: Record<string, ComponentType<{ host: unknown }>>
  settings?: Record<string, ComponentType<{ host: unknown }>>
  /** A first-run step: given the wizard's own step props too, as the app's own step had them. */
  setup?: Record<string, ComponentType<Record<string, unknown>>>
  /** What a title's "Manage" menu offers for a media kind whose player it claims, each opening a
   * dialog of its own (web host API 5; integration.json has no field for it yet, so the claim is
   * the player's). */
  itemMenu?: Record<string, (item: unknown, who: { admin: boolean }) => ItemMenuEntry[]>
  /** An engine that plays through the app's own audio element, for a media kind whose player it
   * claims (audio/engineSlot.tsx). */
  audioEngines?: Record<string, unknown>
  /** The shared features its integration.json says it offers to other bundles (provides, web),
   * by name: what host.features.get(name) gives them (web host API 6, moduleFeatures.ts). */
  features?: Record<string, unknown>
}
export type PlayerProps = { host: unknown; item: unknown; params: Record<string, string | undefined>; startAt: number | null }
export type ItemMenuEntry = { key: string; label: string; icon?: string; Dialog: ComponentType<{ host: unknown; item: unknown; onClose: () => void; onSaved: () => void }> }
export type RouteProps = { host: unknown; params: Record<string, string | undefined> }

export type ModuleWeb = { module: string; version: string; part: WebPart }

// ---------------------------------------------------------------- what the server says is in use

const CACHE = 'wms.moduleWeb.v1'
// The module API whose bundles are used (moduleBundles.tsx): a bundle's `api` is its manifest's.
const MODULE_API = 7

function readCache(): ModuleWeb[] {
  try {
    const v = JSON.parse(localStorage.getItem(CACHE) || '[]')
    return Array.isArray(v) ? v : []
  } catch { return [] }
}

// Known at once from the last answer this browser had, so a page a module draws isn't first
// drawn by the app's own copy; then from the server, and a change re-renders.
let known: ModuleWeb[] = readCache()
let asked = false
let asking: Promise<void> = Promise.resolve()
const listeners = new Set<() => void>()

function ask(): Promise<void> {
  if (asked) return asking
  // Before anyone has signed in (first-time setup, before the account) the server can only refuse (503
  // setup_required), so it isn't asked: setup asks again once the account exists (#494).
  if (!getToken() && location.pathname.startsWith('/setup')) return asking
  asked = true
  asking = api.get<{ bundles: Bundle[] }>('/modules/web').then((r) => {
    const next = (r.bundles || []).filter((b) => b.api <= MODULE_API && b.integration).map((b) => ({ module: b.id, version: b.version, part: b.integration as WebPart }))
    const same = JSON.stringify(next) === JSON.stringify(known)
    try { localStorage.setItem(CACHE, JSON.stringify(next)) } catch { /* private mode */ }
    if (!same) {
      known = next
      listeners.forEach((l) => l())
    }
    // Refused (first-time setup before there's an account) or unreachable: whoever looks next asks again.
  }).catch(() => { asked = false })
  return asking
}

const subscribe = (l: () => void) => { ask(); listeners.add(l); return () => { listeners.delete(l) } }

/** The modules in use and what they add to the web app. */
export function useModuleWeb(): ModuleWeb[] {
  return useSyncExternalStore(subscribe, () => known, () => known)
}

/** Asks the server again: after a module is added, removed or updated, or once there's an account. */
export function refreshModuleWeb(): Promise<void> {
  asked = false
  return ask()
}

// ---------------------------------------------------------------- loading a bundle's registration

const registrations = new Map<string, Promise<Registration | null>>()
// The registrations that have arrived, readable at once. What's drawn after a bundle loaded has
// its registration on its first render, and everything waiting for the same bundle (a module's
// screen and the card Provider around it) gets it in one render: a screen is never drawn first
// and then again inside a Provider that came later, which would start a game twice.
const arrived = new Map<string, Registration | null>()
const arrivals = new Set<() => void>()
const onArrival = (l: () => void) => { arrivals.add(l); return () => { arrivals.delete(l) } }

/** A module's registration: its bundle loaded and register(host) called, once. */
export function registrationOf(module: string): Promise<Registration | null> {
  let p = registrations.get(module)
  if (!p) {
    p = (async () => {
      const m = await bundledModule<Record<string, unknown>>(module, (x) => typeof x.register === 'function')
      if (!m) return null
      const { hostFor } = await import('./moduleHost')
      return ((m.register as (h: unknown) => Registration)(hostFor(module))) || {}
    })().catch(() => null).then((r) => {
      arrived.set(module, r)
      arrivals.forEach((l) => l())
      return r
    })
    registrations.set(module, p)
  }
  return p
}

/** A module's registration if it has arrived: undefined while it hasn't, null with no module. */
function useArrived(module: string | undefined): Registration | null | undefined {
  const now = () => (module ? arrived.get(module) : null)
  return useSyncExternalStore(onArrival, now, now)
}

function useRegistration(module: string | undefined): Registration | null | undefined {
  const reg = useArrived(module)
  useEffect(() => {
    if (module && reg === undefined) void registrationOf(module)
  }, [module, reg])
  return reg
}

// ---------------------------------------------------------------- routes and frames

export type RouteMatch = { module: string; route: WebRoute; params: Record<string, string | undefined> }

// A route's path as a pattern: ":name" is one part of the address, "*" at the end is the rest,
// and a part ending in "*" (wittyplay-*) is any part starting so.
function routeRegex(path: string): { re: RegExp; names: string[] } {
  const names: string[] = []
  const parts = path.split('/').filter(Boolean).map((seg, i, all) => {
    if (seg === '*' && i === all.length - 1) { names.push('*'); return '(?:/(.*))?' }
    if (seg.startsWith(':')) { names.push(seg.slice(1)); return '/([^/]+)' }
    const esc = (t: string) => t.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
    if (seg.endsWith('*')) return '/' + esc(seg.slice(0, -1)) + '[^/]*'
    return '/' + esc(seg)
  })
  return { re: new RegExp('^' + (parts.join('') || '/') + '/?$'), names }
}
const regexCache = new Map<string, { re: RegExp; names: string[] }>()

/** The module route a path is, if a module in use claims it. The first claim wins. */
export function matchModuleRoute(list: ModuleWeb[], pathname: string, frames?: WebRoute['frame'][]): RouteMatch | null {
  for (const m of list) {
    for (const r of m.part.routes || []) {
      if (frames && !frames.includes(r.frame)) continue
      let rx = regexCache.get(r.path)
      if (!rx) { rx = routeRegex(r.path); regexCache.set(r.path, rx) }
      const hit = rx.re.exec(pathname)
      if (hit) return { module: m.module, route: r, params: Object.fromEntries(rx.names.map((n, i) => [n, hit[i + 1]])) }
    }
  }
  return null
}

/** Where a module takes a library of a kind it draws itself (takeover), if one does. */
export function takeoverFor(list: ModuleWeb[], libraryKind: string | undefined, library: string): string | null {
  if (!libraryKind) return null
  for (const m of list) {
    const t = (m.part.takeover || []).find((x) => x.libraryKind === libraryKind)
    if (t) return t.route.replace('{library}', library)
  }
  return null
}

/** One module's screen for a route it claims, with what's missing said if it won't load. */
export function ModuleRouteView({ match, fallback }: { match: RouteMatch; fallback?: ReactNode }) {
  const reg = useRegistration(match.module)
  if (reg === undefined) return <>{fallback ?? null}</>
  const C = reg?.routes?.[match.route.path]
  // Not there at all may change when it's added; there but without this screen won't.
  if (!C) return reg ? <ModuleMissing ids={[match.module]} /> : <ModuleMissing ids={[match.module]} onReady={() => window.location.reload()} />
  const view = <Guarded module={match.module}><C host={hostNow(match.module)} params={match.params} /></Guarded>
  // A path with parameters is drawn inside a route of the same path, so the module's own code
  // reads them (useParams) as it did in the app's routes. One with "*" isn't: a module's own
  // <Routes> under it match whole addresses, as they did in the app's frame.
  if (!match.route.path.includes(':') || match.route.path.includes('*')) return view
  return <Routes><Route path={match.route.path} element={view} /></Routes>
}

// The host object a component is given; the bundle's register(host) had the same one.
const hostCache = new Map<string, unknown>()
function hostNow(module: string): unknown {
  return hostCache.get(module)
}
export function rememberHost(module: string, host: unknown) {
  hostCache.set(module, host)
}

// A module's screen that crashes is reported and replaced with what's missing (or with what the
// caller gives instead); the app goes on.
export class Guarded extends Component<{ module: string; children: ReactNode; instead?: ReactNode }, { crashed: boolean }> {
  state = { crashed: false }
  static getDerivedStateFromError() { return { crashed: true } }
  componentDidCatch(err: unknown) {
    const reason = String((err as Error)?.message || err).slice(0, 400)
    api.post(`/modules/${this.props.module}/failed`, { version: known.find((k) => k.module === this.props.module)?.version || '', reason }).catch(() => {})
  }
  render() { return this.state.crashed ? (this.props.instead ?? <ModuleMissing ids={[this.props.module]} />) : this.props.children }
}

// ---------------------------------------------------------------- cards

/** Provides a module's card parts for the kinds it claims, over the app's own. Its bundle is
 * loaded once the page is idle; until then the app's own drawing stands.
 *
 * The frame is always drawn inside the same two providers, so the bundle arriving changes their values and nothing
 * else. It used to wrap the frame in the module's Provider once it came, a new parent, which drew the whole app again
 * a few seconds after it opened on a busy server and lost whatever was being typed (a folder under Backup's Schedule).
 * A module's Provider is drawn beside the frame instead, around a probe that hands up the card contexts it sets (all a
 * card Provider sets, per CardParts). A frame whose screens start something when they mount is given `hold`: the
 * bundle loads at once, the fallback stands until it has, and then the Provider is its parent from the first render. */
export function ModuleCards({ children, hold, fallback = null }: { children: ReactNode; hold?: boolean; fallback?: ReactNode }) {
  const list = useModuleWeb()
  const owner = list.find((m) => (m.part.cards || []).some((c) => c.mediaKind === 'game'))?.module
  const reg = useArrived(owner)
  useEffect(() => {
    if (!owner || reg !== undefined) return
    const go = () => { void registrationOf(owner) }
    if (hold) { go(); return }
    const w = window as unknown as { requestIdleCallback?: (f: () => void) => number; cancelIdleCallback?: (n: number) => void }
    if (w.requestIdleCallback && w.cancelIdleCallback) {
      const n = w.requestIdleCallback(go)
      return () => w.cancelIdleCallback!(n)
    }
    const t = setTimeout(go, 1)
    return () => clearTimeout(t)
  }, [owner, reg, hold])
  const parts = reg?.cards?.game || null
  const outerArt = useContext(GameArtContext)
  const outerRoute = useContext(CardRouteContext)
  const own = useMemo<GameArtApi | null>(() => parts && parts.art ? {
    art: (a) => parts.art!({ ...a, kind: 'game' }),
    detail: parts.detail ? (a) => parts.detail!({ ...a, kind: 'game' }) : undefined,
    cover: parts.cover ? (a) => parts.cover!({ ...a, kind: 'game' }) : undefined,
  } : null, [parts])
  const [given, setGiven] = useState<CardValues | null>(null)
  const Provider = parts?.Provider
  useEffect(() => { if (!Provider) setGiven(null) }, [Provider])
  if (hold && owner && reg === undefined) return <>{fallback}</>
  // A held frame draws nothing before the bundle, so the Provider can be its parent from its first render.
  if (hold && Provider) return <Provider>{children}</Provider>
  const art = Provider ? (given ? given.art : outerArt) : own || outerArt
  const route = Provider ? (given ? given.route : outerRoute) : parts?.link || outerRoute
  return (
    <>
      {Provider && <Provider><CardProbe onValues={setGiven} /></Provider>}
      <CardRouteContext.Provider value={route}>
        <GameArtContext.Provider value={art}>{children}</GameArtContext.Provider>
      </CardRouteContext.Provider>
    </>
  )
}

type CardValues = { art: GameArtApi | null; route: (to: string) => string }

// CardProbe: inside a module's card Provider, the values it gives the card contexts, handed up before the frame paints.
function CardProbe({ onValues }: { onValues: (v: CardValues) => void }) {
  const art = useContext(GameArtContext)
  const route = useContext(CardRouteContext)
  useLayoutEffect(() => { onValues({ art, route }) }, [art, route, onValues])
  return null
}

// ---------------------------------------------------------------- Settings

export type ModuleSettingsTab = SettingsTab & { module: string }

/** The Settings sections modules draw. */
export function useModuleSettingsTabs(): ModuleSettingsTab[] {
  const list = useModuleWeb()
  return useMemo(() => list.flatMap((m) => (m.part.settings || []).map((s) => ({ ...s, module: m.module }))), [list])
}

/** A module's Settings section. */
export function ModuleSettingsView({ tab }: { tab: ModuleSettingsTab }) {
  const reg = useRegistration(tab.module)
  if (reg === undefined) return null
  const C = reg?.settings?.[tab.id]
  if (!C) return <ModuleMissing ids={[tab.module]} />
  return <Guarded module={tab.module}><C host={hostNow(tab.module)} /></Guarded>
}

// ---------------------------------------------------------------- lazily, for App.tsx

/** A module's full-window screen, for App.tsx, with its own Suspense. */
export const ModuleFrame = ({ match, fallback }: { match: RouteMatch; fallback: ReactNode }) =>
  <Suspense fallback={fallback}><ModuleRouteView match={match} fallback={fallback} /></Suspense>

// ---------------------------------------------------------------- first-run setup

/** A module's first-run step for an id, if a module in use declares one: its component,
 * once its bundle is loaded; undefined while loading, null when none. */
export function useModuleSetupStep(id: string): ComponentType<Record<string, unknown>> | null | undefined {
  const owner = useSetupStepOwner(id)
  const reg = useRegistration(owner)
  if (!owner) return null
  if (reg === undefined) return undefined
  return reg?.setup?.[id] || null
}

/** The module in use that draws a first-run step, if one does. */
export function useSetupStepOwner(id: string): string | undefined {
  return useModuleWeb().find((m) => (m.part.setup || []).some((s) => s.id === id))?.module
}

// ---------------------------------------------------------------- players and a title's menu

/** The module in use that claims the player for a media kind, if one does. */
export function playerOwner(list: ModuleWeb[], mediaKind: string): string | undefined {
  return list.find((m) => (m.part.players || []).some((p) => p.mediaKind === mediaKind))?.module
}

/** A module's player for a media kind: what's missing said if no module in use claims it or it
 * won't load. modules names the modules that could, for "Add it". */
export function ModulePlayer({ mediaKind, modules, fallback, ...props }: Omit<PlayerProps, 'host'> & { mediaKind: string; modules: string[]; fallback: ReactNode }) {
  const owner = playerOwner(useModuleWeb(), mediaKind)
  const reg = useRegistration(owner)
  if (!owner) return <ModuleMissing ids={modules} />
  if (reg === undefined) return <>{fallback}</>
  const C = reg?.players?.[mediaKind]
  if (!C) return <ModuleMissing ids={[owner]} />
  return <Suspense fallback={fallback}><Guarded module={owner}><C host={hostNow(owner)} {...props} /></Guarded></Suspense>
}

/** What a module offers in a title's menu for a media kind it plays, and the dialog open now. */
export function useModuleItemMenu(mediaKind: string | null, item: unknown, admin: boolean) {
  const list = useModuleWeb()
  const owner = mediaKind ? playerOwner(list, mediaKind) : undefined
  const reg = useRegistration(owner)
  const [open, setOpen] = useState<ItemMenuEntry | null>(null)
  const entries = useMemo<ItemMenuEntry[]>(() => (owner && mediaKind && item ? reg?.itemMenu?.[mediaKind]?.(item, { admin }) : null) || [], [owner, mediaKind, item, admin, reg])
  const dialog = (onSaved: () => void) => open && owner ? (
    <Suspense fallback={null}><Guarded module={owner}>
      <open.Dialog host={hostNow(owner)} item={item} onClose={() => setOpen(null)} onSaved={() => { setOpen(null); onSaved() }} />
    </Guarded></Suspense>
  ) : null
  return { entries, choose: setOpen, dialog }
}
