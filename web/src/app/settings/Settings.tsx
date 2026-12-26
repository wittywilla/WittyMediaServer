// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { inSettings } from '../shared/settings/open'
import { settingsAddress } from '../shared/settings/inside'
import { Suspense, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ComponentType, type CSSProperties, type ReactNode } from 'react'
import { Link, Navigate, useLocation, useNavigate } from 'react-router-dom'
import '../shared/settings/settings.css'
import '../shared/settings/menu/menu.css'
import './shell.css'
import { bidi, t, tx } from '../../i18n'
import * as icons from '../../icons'
import { IconClose, IconDown, IconInfo, IconLeft, IconLogout, IconRight, IconSearch, IconUsers } from '../../icons'
import { resolve } from '../../sdui/routes'
import type { MenuRow } from '../../sdui/settingsMenu'
import { Button, IconButton, LinkButton } from '../../ui/Button'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { getAppChoices, getModuleIconPath, getMyLimits, getServer, getSettings, listCrashes, markCrashSeen, type Account, type Settings as ServerSettings } from '../api/client.generated'
import { useChanges } from '../events'
import { canKeep } from '../kept/flag'
import { useReload } from '../forms'
import { useMe, useSession } from '../session'
import { isGrownUp } from '../people/rules'
import { useTitle } from '../ui/a11y'
import { Brand, BrandMark, NotFound, Spinner } from '../ui/parts'
import { ProfilePicture, shownName } from '../profiles'
import { roleName } from '../roles'
import { menuWords, why } from '../words'
import { leaveTvMode } from '../../tvmode/mode'
import type { SearchEntry } from './form/search'
import { hiddenPages, MOVED, moduleAt, moduleHome, moduleLinks, moduleRows, offFor, redirect, type ModuleHere } from './places'
import { readModules } from './moduleHere'
import { ModulesContext } from './ModulesContext'
import { ModuleTabs } from './ModuleTabs'
import { isOpen, menuFor, ownSlug, type Facts } from './menu'
import { BY_ROW, PAGES } from './pages'
import { find, type Findable } from './search'
import { useTvMode } from '../../tvmode/mode'
import { BackToTv } from './TvMode'
import { BASE, serverOrigin } from '../api/http.ts'

const SLUGS = new Set(PAGES.map((p) => p.slug))
// Addresses that only hold other pages: search neither lists them nor takes their words.
const HOLDERS = new Set(['open', 'm', 'v'])
// Addresses outside Settings that this app draws itself.
const APP_ROUTES = new Set(['/pair', '/away', '/help', '/design'])
// Rows whose screen here isn't at the menu's address: the remote and watch parties are pages of their own, for everyone.
const ELSEWHERE: Record<string, string> = { remoteControl: '/remote', watchParty: '/party' }
// What this app can do, for the rows that are only for apps that can.
const HAS = ['looks', 'layoutEditor']
// The rows that are only there while the server can do something, by the server's word for it.
const SERVER_HAS: Record<string, string> = { remote: 'remote', watchParties: 'parties' }

// Where a row of the menu leads in this app: a page of its own, one of the app's other screens, or a page the server
// draws. Nothing, when this app can't open it.
function where(row: MenuRow, me: Account): string {
  if (Object.hasOwn(ELSEWHERE, row.id)) return ELSEWHERE[row.id]
  const address = MOVED[row.path ?? ''] ?? row.path
  const slug = ownSlug({ ...row, path: address }, BY_ROW, SLUGS)
  if (slug) {
    if (!PAGES.find((p) => p.slug === slug)!.shown(me)) return ''
    const part = (address || '').split('#')[1]
    return `/settings/${slug}${BY_ROW[row.id] ? '#' + row.id : part ? '#' + part : ''}`
  }
  const path = (address || '').split('#')[0]
  if (!path || path.startsWith('/settings')) return ''
  if (APP_ROUTES.has(path)) return inSettings(path)
  const at = resolve(path)
  // A page the server draws, in this menu, opens inside Settings.
  return at && at.kind === 'page' && at.page ? settingsAddress(at.page, at.page) : ''
}

const iconOf = (name: string): ReactNode => { const Icon = (icons as unknown as Record<string, ComponentType | undefined>)['Icon' + name]; return Icon ? <Icon /> : <IconInfo /> }

// A module's row has its picture, what it does under its name, and the addresses of its own pages.
type MenuLine = { id: string; to: string; title: string; icon: ReactNode; tint: string; sub?: string; off?: boolean; also?: string[] }
type MenuPart = { id: string; title: string; rows: MenuLine[] }

// A module's picture, or its first letter where it has none: the first after the word so many names begin with.
function ModulePicture({ module }: { module: ModuleHere }) {
  const [none, setNone] = useState(false)
  if (none) return <>{(module.name.replace(/^Witty(?=.)/, '') || module.name).slice(0, 1).toUpperCase()}</>
  return <img src={`${BASE}${getModuleIconPath(module.id)}?v=${encodeURIComponent(module.version)}`} alt="" loading="lazy" onError={() => setNone(true)} />
}

function menuOf(me: Account, facts: Facts, here: ModuleHere[]): MenuPart[] {
  const hidden = hiddenPages(facts.off || [])
  const shut = (to: string) => hidden.includes(/^\/settings\/([a-z0-9-]+)/.exec(to)?.[1] ?? '')
  // A child's and a guest's names are given to them, so their row is the account page by its own name.
  const given = (id: string) => id === 'names' && !isGrownUp(me.role)
  const parts: MenuPart[] = menuFor(facts, (row) => { const to = where(row, me); return shut(to) ? '' : given(row.id) ? to.split('#')[0] : to }).map(({ group, rows }) => ({
    id: group.id, title: tx(group.title), rows: rows.map(({ row, to }) => ({ id: row.id, to, title: given(row.id) ? t('Your account') : menuWords(row.title), icon: iconOf(row.icon), tint: row.tint || 'var(--accent)' })),
  }))
  // Pages the menu has no row for join the group they name, after its rows. One the server's menu has a row for is there.
  for (const p of PAGES) {
    if (!p.group || !p.shown(me) || hidden.includes(p.slug) || parts.some((g) => g.rows.some((r) => r.to.split('#')[0] === '/settings/' + p.slug))) continue
    const line = { id: p.slug, to: '/settings/' + p.slug, title: p.title(), icon: iconOf(p.icon || 'Tune'), tint: 'var(--accent)' }
    const part = parts.find((g) => g.id === p.group)
    if (part) part.rows.push(line); else parts.push({ id: p.group, title: t('More'), rows: [line] })
  }
  // What is kept on this device, where this browser can keep anything.
  if (canKeep() && !(facts.off || []).includes('downloads')) parts.find((g) => g.id === 'device')?.rows.push({ id: 'downloads', to: '/downloads', title: t('Downloads'), icon: iconOf('Download'), tint: '#0a6fb8' })
  // Every module with something to set or a page of its own, under the Modules group and nowhere else.
  const lines: MenuLine[] = moduleRows(here, me.role, facts.off).map((m) => ({
    id: 'module-' + m.id, to: moduleHome(m.id), title: m.name, icon: <ModulePicture module={m} />, tint: '#7f46b8',
    sub: m.summary, off: m.off, also: moduleLinks(m, me.role, facts.off).flatMap((l) => (l.to ? [l.to] : [])),
  }))
  if (lines.length) {
    const part = parts.find((g) => g.id === 'modules')
    if (part) part.rows.push(...lines)
    // Someone who is no administrator has no row of the menu's own there.
    else parts.splice(parts.findIndex((g) => g.id === 'yours') + 1, 0, { id: 'modules', title: t('Modules'), rows: lines })
  }
  // Language comes first of everything, under the globe: the one who can't read the page finds it by its place.
  for (const part of parts) {
    const at = part.rows.findIndex((r) => r.to.split('#')[0] === '/settings/language')
    if (at < 0) continue
    const [row] = part.rows.splice(at, 1)
    parts[0].rows.unshift({ ...row, icon: iconOf('Globe') })
    break
  }
  return parts.filter((p) => p.rows.length)
}

// Where the menu is a page of its own: on a phone, below this width.
const NARROW = '(max-width: 760px)'
const watchNarrow = (changed: () => void) => { const q = matchMedia(NARROW); q.addEventListener('change', changed); return () => q.removeEventListener('change', changed) }
const useNarrow = () => useSyncExternalStore(watchNarrow, () => matchMedia(NARROW).matches)

// The room Settings has is what counts, not the window: beside a look's side column, or at larger text, the frame's
// content box can be narrow in a wide window. Under this many times the text's own size the menu is a page of its own too (shell.css
// folds the columns at the same width of the same box). The window's width answers until the box has been measured,
// which is before the first paint.
const ROOM = 40 // rem: 640 px at the usual text size
const textSize = () => parseFloat(getComputedStyle(document.documentElement).fontSize) || 16
const roomOf = (box: HTMLElement) => { const cs = getComputedStyle(box); return box.clientWidth - parseFloat(cs.paddingInlineStart) - parseFloat(cs.paddingInlineEnd) }
function useRoomUnder(px: number) {
  const [tight, setTight] = useState(false)
  useLayoutEffect(() => {
    const box = document.getElementById('main')
    if (!box) return
    setTight(roomOf(box) < px)
    if (typeof ResizeObserver === 'undefined') return
    const watch = new ResizeObserver((seen) => {
      const at = seen[seen.length - 1]
      setTight((at?.contentBoxSize?.[0]?.inlineSize ?? roomOf(box)) < px)
    })
    watch.observe(box)
    return () => watch.disconnect()
  }, [px])
  return tight
}
function useSmall() {
  const narrow = useNarrow(), tight = useRoomUnder(ROOM * textSize())
  return narrow || tight
}

// Two columns of groups when both fit at the text's own size (menu.css .two: 21rem each, and the gap between them).
function useTwoColumns() {
  return !useRoomUnder(43.5 * textSize())
}

const inRow = (r: MenuLine) => (
  <>
    <span className="sm-ic" style={{ '--tint': r.tint } as CSSProperties} aria-hidden="true">{r.icon}</span>
    <span className="sm-name"><bdi>{r.title}</bdi>{r.off && <span className="set-pill">{t('Off')}</span>}{r.sub && <small dir="auto">{r.sub}</small>}</span>
  </>
)

function RowLink({ r, on, picked }: { r: MenuLine; on: boolean; picked?: () => void }) {
  return (
    <Link to={r.to} className={'sm-row' + (on ? ' on' : '')} aria-current={on ? 'page' : undefined} onClick={picked}>
      {inRow(r)}
      <IconRight className="sm-go" />
    </Link>
  )
}

// Whether the Modules group is folded away, remembered on this device.
const FOLDED = 'wms.settings.modules.folded'
function useFolded(): [boolean, () => void] {
  const [folded, setFolded] = useState(() => { try { return localStorage.getItem(FOLDED) === '1' } catch { return false } })
  return [folded, () => {
    setFolded(!folded)
    try { localStorage.setItem(FOLDED, folded ? '' : '1') } catch { /* kept for this visit only */ }
  }]
}

// The rows this person may open, in the menu's groups.
function Rows({ menu, variant }: { menu: MenuPart[]; variant: 'nav' | 'list' }) {
  const { pathname, hash } = useLocation()
  const rows = menu.flatMap((g) => g.rows)
  const every = rows.map((r) => r.to)
  const [folded, fold] = useFolded()
  const under = (to: string) => pathname === to || pathname.startsWith(to + '/')
  // One row is lit: two of them may lead to the same part of a page (Layout, Edit layout). A module's own pages light its row.
  const open = rows.find((r) => r.also?.some(under)) ?? rows.find((r) => isOpen(r.to, pathname, hash, every))
  const tv = useTvMode()
  const wide = useTwoColumns() && !tv
  const group = (g: MenuPart) => (
    <section key={g.id} className="sm-group" aria-label={g.title}>
      {g.id === 'modules'
        ? <h2 className="sm-group-h"><button type="button" className="sm-fold" aria-expanded={!folded} onClick={fold}>{g.title}<IconDown /></button></h2>
        : <h2 className="sm-group-h" aria-hidden="true">{g.title}</h2>}
      {!(g.id === 'modules' && folded) && <div className="sm-rows">{g.rows.map((r) => <RowLink key={r.id} r={r} on={r === open} />)}</div>}
    </section>
  )
  return (
    <div className={'sm-groups sm-' + variant + (variant === 'list' && wide ? ' two' : '')}>
      {variant === 'list' && wide ? twoColumns(menu).map((side, i) => <div key={i} className="sm-side">{side.map(group)}</div>) : menu.map(group)}
    </div>
  )
}

/** The groups in two columns of about the same height, each group whole: the next one goes under the shorter column. */
function twoColumns(menu: MenuPart[]): [MenuPart[], MenuPart[]] {
  const sides: [MenuPart[], MenuPart[]] = [[], []], tall = [0, 0]
  for (const g of menu) {
    const to = tall[0] <= tall[1] ? 0 : 1
    sides[to].push(g)
    tall[to] += g.rows.length + 1 // its heading and the gap are about one row
  }
  return sides
}

// The same list while it says the same, for what is worked out from it.
function useStable(list: string[]) {
  const key = list.join()
  // eslint-disable-next-line react-hooks/exhaustive-deps
  return useMemo(() => list, [key])
}

// The menu as it is now: what the owner turned off or this profile may not do hides its rows, and a module's rows are
// there while the module is. Until that is known nothing of the server's is hidden: the pages themselves say no.
function useMenu() {
  const me = useMe()
  const { http, server } = useSession()
  const choices = useReload(() => getAppChoices(http))
  const limits = useReload(() => getMyLimits(http))
  const modules = useReload(() => readModules(http, me.role === 'admin'))
  const now = useReload(() => getServer(http).catch(() => undefined))
  useChanges(['server'], choices.reload)
  useChanges(['me', 'accounts'], limits.reload)
  useChanges(['module', 'moduleSettings'], modules.reload)
  useChanges(['server'], now.reload)
  const here = modules.value ?? []
  const can = now.value?.features ?? server.features ?? []
  const has = [...HAS, ...can.flatMap((f) => (Object.hasOwn(SERVER_HAS, f) ? [SERVER_HAS[f]] : []))]
  const off = offFor(me.role, limits.value?.features, choices.value?.shareLinks)
  return { menu: menuOf(me, { role: me.role, has, off }, here), hidden: useStable(hiddenPages(off)), modules: modules.value ?? (modules.failed ? [] : undefined) }
}

/** The same rows on a page of someone else's: TV mode's You. */
export function SettingsRows() {
  return <Rows menu={useMenu().menu} variant="list" />
}

type Found = Findable & { line: MenuLine }

// Other words people look for a module's page by, by the name it declares the page under.
function moduleWords(slot: string): string {
  if (slot === 'channels') return t('Live TV tuners antenna channels guide IPTV')
  if (slot === 'gaming') return t('consoles cores emulators games')
  if (slot === 'controllers') return t('controller gamepad joystick buttons')
  if (slot === 'couch') return t('game PCs streaming')
  return ''
}

// The single settings, once something is typed: their words come then, and an administrator's server settings say which
// of them this server has.
function useEntries(typed: boolean, admin: boolean): SearchEntry[] {
  const { http } = useSession()
  const [entries, setEntries] = useState<SearchEntry[]>([])
  useEffect(() => {
    if (!typed) return
    let live = true
    const saved: Promise<ServerSettings | undefined> = admin ? getSettings(http).catch(() => undefined) : Promise.resolve(undefined)
    Promise.all([import('./searchEntries'), saved]).then(([m, s]) => { if (live) setEntries(m.searchEntries(s)) }, () => undefined)
    return () => { live = false }
  }, [typed, admin, http])
  return entries
}

// The menu, with a search above it that finds a page by its name or by what is on it. Enter opens the first one found.
function Menu({ menu, hidden, me, variant, modules }: { menu: MenuPart[]; hidden: string[]; me: Account; variant: 'nav' | 'list'; modules: ModuleHere[] }) {
  const [query, setQuery] = useState('')
  const navigate = useNavigate()
  const id = useId()
  const box = useRef<HTMLInputElement>(null)
  const list = useRef<HTMLDivElement>(null)
  const entries = useEntries(!!query.trim(), me.role === 'admin')
  const all = useMemo<Found[]>(() => {
    const seen = new Set<string>()
    const out: Found[] = []
    // A module's row is found by what it does and sets, and each of its pages by its name and what it is for.
    const more = new Map<string, string>()
    for (const m of moduleRows(modules, me.role)) {
      const links = moduleLinks(m, me.role)
      more.set('module-' + m.id, [m.summary, ...m.sets, ...links.flatMap((l) => [l.title, moduleWords(l.slot)])].join(' '))
      for (const l of links) if (l.to) out.push({ line: { id: `module-${m.id}-${l.key}`, to: l.to, title: l.title, icon: <ModulePicture module={m} />, tint: '#7f46b8' }, group: m.name, words: `${moduleWords(l.slot)} ${m.name}` })
    }
    for (const g of menu) for (const r of g.rows) {
      const slug = /^\/settings\/([a-z0-9-]+)/.exec(r.to)?.[1]
      const page = slug && !HOLDERS.has(slug) ? PAGES.find((p) => p.slug === slug) : undefined
      out.push({ line: r, group: g.title, words: more.get(r.id) ?? (page && !seen.has(page.slug) ? `${page.title()} ${page.words?.() ?? ''}` : '') })
      if (page) seen.add(page.slug)
    }
    // Pages that have no row of their own are found too.
    for (const p of PAGES) if (!HOLDERS.has(p.slug) && !seen.has(p.slug) && !hidden.includes(p.slug) && p.shown(me)) out.push({ line: { id: p.slug, to: '/settings/' + p.slug, title: p.title(), icon: iconOf(p.icon || 'Tune'), tint: 'var(--accent)' }, group: '', words: p.words?.() ?? '' })
    for (const e of entries) {
      const p = PAGES.find((x) => x.slug === e.page)
      if (p?.shown(me) && !hidden.includes(p.slug)) out.push({ line: { id: 's-' + e.id, to: `/settings/${p.slug}#${e.id}`, title: e.title(), icon: iconOf(p.icon || 'Tune'), tint: 'var(--accent)' }, group: p.title(), words: e.desc?.() ?? '' })
    }
    return out
  }, [menu, me, entries, hidden, modules])
  const found = query.trim() ? find(all, query) : null
  return (
    <>
      <form className="set-search" role="search" onSubmit={(e) => {
        e.preventDefault()
        if (!found?.length) return
        navigate(found[0].line.to)
        setQuery('')
      }}>
        <label htmlFor={id} className="sr-only">{t('Search settings')}</label>
        <IconSearch size={16} aria-hidden="true" />
        <input ref={box} id={id} type="search" value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t('Search settings')} autoComplete="off" spellCheck={false}
          onKeyDown={(e) => {
            if (e.key === 'Escape' && query) { e.preventDefault(); setQuery('') }
            if (e.key === 'ArrowDown' && found?.length) { e.preventDefault(); list.current?.querySelector<HTMLElement>('.sm-row')?.focus() }
          }} />
        {query && <IconButton label={t('Clear the search')} size="sm" onClick={() => { setQuery(''); box.current?.focus() }}><IconClose /></IconButton>}
      </form>
      <p className="sr-only" role="status">{found ? (found.length ? t('{n} found', { n: found.length }) : t('Nothing found')) : ''}</p>
      {found ? (
        found.length ? (
          <div ref={list} className={'sm-groups sm-' + variant} onKeyDown={(e) => {
            if (e.key === 'Escape') { e.preventDefault(); setQuery(''); box.current?.focus(); return }
            if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return
            e.preventDefault()
            const links = [...e.currentTarget.querySelectorAll<HTMLElement>('.sm-row')]
            const at = links.indexOf(document.activeElement as HTMLElement) + (e.key === 'ArrowDown' ? 1 : -1)
            if (at < 0) box.current?.focus(); else links[at]?.focus()
          }}>
            <section className="sm-group" aria-label={t('Found')}>
              <div className="sm-rows">{found.map((f) => <RowLink key={f.line.id} r={f.line} on={false} picked={() => setQuery('')} />)}</div>
            </section>
          </div>
        ) : <p className="set-search-none muted">{t('Nothing in Settings matches “{query}”.', { query: query.trim() })} <Link to={`/help?q=${encodeURIComponent(query.trim())}`}>{t('Search help')}</Link></p>
      ) : <Rows menu={menu} variant={variant} />}
    </>
  )
}

// Who is signed in, above the menu when the menu is the page.
function Person({ wide, tv }: { wide: boolean; tv: boolean }) {
  const me = useMe()
  const go = useNavigate()
  return (
    <section className={'sm-person' + (wide ? ' wide' : '')} aria-label={shownName(me)}>
      <ProfilePicture who={me} big />
      <div className="sm-person-name"><bdi>{shownName(me)}</bdi></div>
      <div className="sm-person-sub">{shownName(me) !== me.name && <><bdi>@{me.name}</bdi> · </>}{roleName(me.role)}</div>
      <div className="sm-person-actions" data-nav-group>
        <LinkButton to="/switch" icon={<IconUsers />}>{t('Switch profile')}</LinkButton>
        {tv && <Button onClick={() => { leaveTvMode(); void go('/', { replace: true }) }}>{t('Leave TV mode')}</Button>}
        {wide && <SignOut />}
      </div>
    </section>
  )
}

function SignOut() {
  const go = useNavigate()
  const out = async () => { if (await ask({ title: t('Sign out?'), confirm: t('Sign out'), danger: true })) void go('/sign-out') }
  return <Button icon={<IconLogout />} onClick={() => void out()}>{t('Sign out')}</Button>
}

// Which server this is, under the menu: its name, the address it was opened at, and its key to compare by eye.
function ThisServer({ signOut }: { signOut: boolean }) {
  const { server } = useSession()
  return (
    <section className="sm-group sm-server" aria-label={t('This server')}>
      <h2 className="sm-group-h">{t('This server')}</h2>
      <div className="sm-server-card">
        <BrandMark server={server} />
        <div className="sm-server-text">
          <b><Brand server={server} /></b>
          <span><bdi>{serverOrigin()}</bdi></span>
          {server.fingerprint && <small>{t('Server fingerprint {fingerprint}', { fingerprint: bidi(server.fingerprint) })}</small>}
        </div>
      </div>
      {signOut && <div className="sm-server-actions"><SignOut /></div>}
    </section>
  )
}

// A stop an administrator hasn't looked at yet is pointed out on every page of Settings. A part that broke while the
// server went on is listed on the logs page, and isn't called a stop here. Asked again on leaving the
// logs page, where it may just have been dealt with.
function CrashNotice() {
  const { http } = useSession()
  const [unseen, setUnseen] = useState<string[]>([])
  useEffect(() => {
    let live = true
    // Without the list there is nothing to point out.
    listCrashes(http).then((l) => { if (live) setUnseen(l.crashes.filter((c) => !c.seen && c.kind === 'unclean stop').map((c) => c.id)) }, () => undefined)
    return () => { live = false }
  }, [http])
  if (!unseen.length) return null
  const dismiss = () => {
    Promise.all(unseen.map((id) => markCrashSeen(http, id))).then(() => setUnseen([]), (e) => toast(why(e), { tone: 'danger' }))
  }
  return (
    <div className="set-crash" role="status">
      <Link to="/settings/logs?tab=crashes">{t('The server stopped unexpectedly. See what happened')}</Link>
      <IconButton label={t('Dismiss this notice')} size="sm" onClick={dismiss}><IconClose /></IconButton>
    </div>
  )
}

const NONE: ModuleHere[] = []

export default function Settings() {
  const me = useMe()
  const small = useSmall()
  const tv = useTvMode()
  // Across the room a page has the whole screen, and the menu is a page of its own.
  const narrow = small || tv
  const { pathname, hash } = useLocation()
  const { menu, hidden, modules } = useMenu()
  const here = modules ?? NONE
  const [, slug, ...rest] = pathname.split('/').filter(Boolean)
  const open = PAGES.find((p) => p.slug === slug)
  useTitle(open ? open.title() : t('Settings'))

  // The open page's row is in sight in the list beside it, however long the list is. Only the list moves, not the page.
  const side = useRef<HTMLElement>(null)
  useEffect(() => {
    const row = side.current?.querySelector<HTMLElement>('.sm-row.on')
    if (!side.current || !row) return
    const list = side.current.getBoundingClientRect(), at = row.getBoundingClientRect()
    const room = at.height * 1.5 // clear of the list's faded end
    if (at.bottom + room > list.bottom || at.top < list.top) side.current.scrollTop += at.top - list.top - list.height / 2
  }, [slug, menu])

  if (!slug) {
    // The menu as a page: who is signed in and every group, one column on a phone, two on a computer and a television.
    const wide = !small || tv
    const list = <Menu menu={menu} hidden={hidden} me={me} variant="list" modules={here} />
    return (
      <div className={'sm-home' + (wide ? ' wide' : '') + (tv ? ' tv' : '')}>
        <h1 className="sr-only">{t('Settings')}</h1>
        {wide ? <><div className="sm-left"><Person wide tv={tv} /></div><div className="sm-right">{list}<ThisServer signOut={false} /></div></>
          : <><Person wide={false} tv={false} />{list}<ThisServer signOut /></>}
      </div>
    )
  }
  if (!open) {
    const to = redirect([slug, ...rest].join('/'), hash, me.role, modules)
    return to ? <Navigate to={to.includes('#') || slug === 'users' ? to : to + hash} replace /> : <Spinner />
  }
  if (rest.length && !open.below) return <NotFound />
  // A page this person can't open goes back to what they can.
  // One module's page is everyone's who has something of their own there; the manager itself is an administrator's.
  if (!open.shown(me) && !(slug === 'modules' && rest.length === 1)) return <Navigate to="/settings" replace />
  const Page = open.page
  const at = here.find((m) => m.id === moduleAt(pathname, here, me.role))
  return (
    <div className="app-settings">
      {!narrow && (
        <nav className="set-nav" ref={side} aria-label={t('Settings')}>
          <p className="app-settings-title"><Link to="/settings">{t('Settings')}</Link></p>
          <Menu menu={menu} hidden={hidden} me={me} variant="nav" modules={here} />
        </nav>
      )}
      <div className="set-main">
        {!tv && <BackToTv />}
        {small && !tv && <Link to="/settings" className="back-link set-back"><IconLeft size={18} /><span>{t('Settings')}</span></Link>}
        {me.role === 'admin' && slug !== 'logs' && <CrashNotice />}
        {at && <ModuleTabs module={at} />}
        <ModulesContext.Provider value={modules}><Suspense fallback={<Spinner />}><Page /></Suspense></ModulesContext.Provider>
      </div>
    </div>
  )
}
