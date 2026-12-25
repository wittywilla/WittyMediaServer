// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// One router for every place in the app (docs/SDUI.md, "Routes"): an address is a
// server-driven page asked for with some parameters, or one of the app's own screens.
// The table is the catalogue's; this copy is what the app starts with, and
// GET /sdui/catalog replaces it when a server has more.

import type { Action } from './screens.ts'

export type RouteRule = { route: string; page?: string; native?: string; params?: Record<string, string> }

export const ROUTES: RouteRule[] = [
  { route: '/', page: 'home' },
  { route: '/libraries', page: 'libraries' },
  { route: '/library/{library}', page: 'library', params: { library: '{library}' } },
  { route: '/item/{item}', page: 'detail', params: { item: '{item}' } },
  { route: '/show/{show}', page: 'detail', params: { show: '{show}' } },
  { route: '/album/{library}', page: 'detail', params: { album: '?album', artist: '?artist', library: '{library}' } },
  { route: '/collections/{collection}', page: 'detail', params: { collection: '{collection}' } },
  { route: '/person/{person}', page: 'detail', params: { person: '{person}' } },
  { route: '/collections', page: 'collections' },
  { route: '/search', page: 'search', params: { q: '?q' } },
  // /tv is not here: the TV module declares it (app/modules/ModuleAddress.tsx).
  { route: '/music', page: 'music' },
  { route: '/photos', page: 'photos' },
  { route: '/books', page: 'books' },
  { route: '/games', page: 'games' },
  // A custom page may be opened about something: a title (item), a name, with what it is of (catalogue: Params).
  { route: '/page/{id}', page: '{id}', params: { item: '?item', name: '?name', of: '?of' } },
  // The administrators' pages: the You page's Libraries row opens /manage/libraries, whose rows open a library's scan choices as a layer.
  { route: '/manage/libraries', page: 'manage-libraries' },
  { route: '/manage/library/{item}', page: 'manage-library', params: { item: '{item}' } },
  { route: '/manage/matches', page: 'fix-matches' },
  { route: '/manage/match/{item}', page: 'match', params: { item: '{item}' } },
  { route: '/settings', native: 'settings' },
  { route: '/settings/{section}', native: 'settings' },
  { route: '/tv/guide', native: 'guide' },
  { route: '/tv/recordings', native: 'guide' },
  { route: '/tv/watch/{key}', native: 'livePlayer' },
  { route: '/watch/{item}', native: 'player' },
  { route: '/play/{item}', native: 'player' },
  { route: '/read/{item}', native: 'reader' },
  { route: '/game/{item}', native: 'game' },
  { route: '/you', native: 'profiles' },
  { route: '/pair', native: 'pair' },
]

export type Resolved =
  | { kind: 'page'; page: string; params: Record<string, string> }
  | { kind: 'native'; screen: string; vars: Record<string, string> }

// The query parameters each kind of page takes, beside what its route gives it.
const PASSED = ['at', 'of', 'tab', 'sort', 'desc', 'genre', 'decade', 'year', 'content', 'resolution', 'watched', 'studio', 'network', 'tag', 'season',
  // The rest of the app's own Filters panel and saved views (pages/library/Filters.tsx).
  'series', 'kind', 'disc', 'minRating', 'within', 'audio', 'subtitle', 'format', 'edition', 'search', 'seed', 'service', 'reading']

function matchRule(rule: RouteRule, path: string): Record<string, string> | null {
  const want = rule.route.split('/'), got = path.split('/')
  if (want.length !== got.length) return null
  const vars: Record<string, string> = {}
  for (let i = 0; i < want.length; i++) {
    const w = want[i]
    if (w.startsWith('{') && w.endsWith('}')) {
      if (!got[i]) return null
      try { vars[w.slice(1, -1)] = decodeURIComponent(got[i]) } catch { return null }
    } else if (w !== got[i]) return null
  }
  return vars
}

// resolve: what shows an address. null: nothing in the table does, so it is one of the
// app's own pages the table doesn't know (Help, a module's page).
export function resolve(pathname: string, search = '', rules: RouteRule[] = ROUTES): Resolved | null {
  const path = pathname.length > 1 ? pathname.replace(/\/+$/, '') : pathname
  const query = new URLSearchParams(search)
  for (const rule of rules) {
    const vars = matchRule(rule, path)
    if (!vars) continue
    if (rule.native) return { kind: 'native', screen: rule.native, vars }
    const fill = (v: string) => (v.startsWith('{') ? vars[v.slice(1, -1)] : v.startsWith('?') ? query.get(v.slice(1)) : v) || ''
    const params: Record<string, string> = {}
    for (const [k, v] of Object.entries(rule.params || {})) { const x = fill(v); if (x) params[k] = x }
    for (const k of PASSED) { const x = query.get(k); if (x && !(k in params)) params[k] = x }
    // A page of a module's or of someone's own is asked for with everything its address says: its sources read what they know.
    if (rule.route === '/page/{id}') for (const [k, x] of query) if (x && !(k in params)) params[k] = x
    // The app's own Filters and saved views name a streaming service `platform`; a page takes it
    // as `service`, since `platform` there is the device's.
    const service = query.get('platform')
    if (service && !params.service) params.service = service
    return { kind: 'page', page: fill(rule.page || ''), params }
  }
  return null
}

// The app's own screens by name, where a screen has an address in the web app.
export const NATIVE_ROUTES: Record<string, string> = {
  settings: '/settings', guide: '/tv/guide', profiles: '/you', pair: '/pair', collections: '/collections',
  remote: '/settings/remote-control', signOut: '/sign-out', nowPlaying: '', downloads: '',
}

// What an action comes to in this app. Pure, so it can be tested: the page carries it out.
export type Step =
  | { do: 'go'; to: string }
  | { do: 'layer'; to: string }
  | { do: 'back' }
  | { do: 'play'; item: string; resume: boolean; shuffle?: boolean; radio?: boolean; version?: string }
  // A stream this server gives by address (a play action's url), in the app's own player.
  | { do: 'stream'; url: string; title?: string; muted: boolean }
  // Something of a module's own by its key, for the app's own player (openModulePlay).
  | { do: 'module'; module: string; key: string }
  | { do: 'open'; url: string }
  | { do: 'screen'; screen: string; item?: string }
  | { do: 'tab'; tabs: string; tab: string }
  | { do: 'refresh' }
  // A command the server runs, by its op (a module's as <module>:<name>): which ops there are is the server's to know.
  | { do: 'command'; op: string }
  // A text for the clipboard, a file of this server's to save, a file to ask for and send before its command runs.
  | { do: 'copy'; text: string }
  | { do: 'download'; url: string; filename?: string }
  | { do: 'upload'; op: string; name: string; accept: string[]; maxMb?: number }
  // A command this app answers itself, with its params: the game player's rewind and remap panels.
  | { do: 'client'; op: string; params: Record<string, unknown> }
  | { do: 'nothing' }

const safeRoute = (to: string) => to.startsWith('/') && !to.startsWith('//')

// The ops the app answers with a panel of its own, with no request.
const CLIENT_OPS = new Set(['rewind.open', 'controller.remap'])

// A path of this server under `base`: no other host, no scheme, no way out of it with . or .. or a backslash, at most
// 2048 characters. What comes after # is dropped.
function serverPath(url: unknown, base: string): string | null {
  if (typeof url !== 'string' || url.length > 2048) return null
  const at = url.split('#')[0]
  if (!at.startsWith(base) || at.includes('\\') || /[\u0000-\u001f\s]/.test(at)) return null
  for (const part of at.split('?')[0].split('/')) {
    let d: string
    try { d = decodeURIComponent(part) } catch { return null }
    if (d === '.' || d === '..' || d.includes('/') || d.includes('\\')) return null
  }
  return at
}

/** A stream address the app plays, or null: only a path of this server under /api/v2/. */
export const serverStream = (url: unknown): string | null => serverPath(url, '/api/v2/')
/** A file the app saves, or null: only a path of this server under /api/. */
export const serverFile = (url: unknown): string | null => serverPath(url, '/api/')

export function plan(a: Action | undefined, opts: { externalLinks?: boolean } = {}): Step {
  if (!a) return { do: 'nothing' }
  switch (a.type) {
    case 'navigate': return a.to && safeRoute(a.to) ? { do: a.as === 'layer' ? 'layer' : 'go', to: a.to } : { do: 'nothing' }
    case 'back': return { do: 'back' }
    case 'play': {
      // An item or an address, never both: a play that names both is refused, as one whose address isn't this server's.
      if (a.item && a.url !== undefined) return { do: 'nothing' }
      if (a.item) return { do: 'play', item: a.item, resume: a.params?.resume !== false, ...(a.params?.shuffle === true ? { shuffle: true } : {}), ...(a.params?.radio === true ? { radio: true } : {}), ...(typeof a.params?.version === 'string' && a.params.version ? { version: a.params.version } : {}) }
      const { module, key } = a.params ?? {}
      if (a.url === undefined && typeof module === 'string' && module && typeof key === 'string' && key) return { do: 'module', module, key }
      const url = serverStream(a.url)
      if (!url) return { do: 'nothing' }
      const title = typeof a.params?.title === 'string' && a.params.title.trim() ? a.params.title.trim().slice(0, 200) : undefined
      return { do: 'stream', url, ...(title ? { title } : {}), muted: a.params?.muted === true }
    }
    case 'external': return a.url && /^https?:\/\//i.test(a.url) && opts.externalLinks !== false ? { do: 'open', url: a.url } : { do: 'nothing' }
    case 'native': {
      if (!a.to) return { do: 'nothing' }
      const item = typeof a.params?.item === 'string' ? a.params.item : undefined
      const to = NATIVE_ROUTES[a.to]
      // A screen with an address is a place to go; the others the page opens itself.
      if (to && !item) return { do: 'go', to }
      return { do: 'screen', screen: a.to, item }
    }
    case 'command':
      switch (a.op) {
        case 'selectTab': return typeof a.params?.tab === 'string' ? { do: 'tab', tabs: typeof a.params?.tabs === 'string' ? a.params.tabs : '', tab: a.params.tab } : { do: 'nothing' }
        case 'refresh': return { do: 'refresh' }
      }
      if (!a.op) return { do: 'nothing' }
      return CLIENT_OPS.has(a.op) ? { do: 'client', op: a.op, params: a.params || {} } : { do: 'command', op: a.op }
    case 'copy': return typeof a.params?.text === 'string' && a.params.text ? { do: 'copy', text: a.params.text } : { do: 'nothing' }
    case 'download': {
      const url = serverFile(a.url)
      const name = typeof a.params?.filename === 'string' ? a.params.filename.replace(/[\\/\u0000-\u001f]/g, '').trim().slice(0, 200) : ''
      return url ? { do: 'download', url, ...(name ? { filename: name } : {}) } : { do: 'nothing' }
    }
    // Sent, then run as its command with params.upload: without a name the server couldn't tell which action it is for.
    case 'upload': {
      const name = a.params?.name
      if (!a.op || typeof name !== 'string' || !name) return { do: 'nothing' }
      const accept = Array.isArray(a.params?.accept) ? a.params.accept.filter((x): x is string => typeof x === 'string') : []
      const mb = Number(a.params?.maxMb)
      return { do: 'upload', op: a.op, name, accept, ...(mb > 0 ? { maxMb: mb } : {}) }
    }
  }
  // An action type this app doesn't know does nothing.
  return { do: 'nothing' }
}


// withQuery: an address with some of its query changed; '' takes a parameter away.
export function withQuery(pathname: string, search: string, change: Record<string, string>): string {
  const q = new URLSearchParams(search)
  for (const [k, v] of Object.entries(change)) { if (v) q.set(k, v); else q.delete(k) }
  const s = q.toString()
  return pathname + (s ? '?' + s : '')
}
