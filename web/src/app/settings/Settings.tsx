// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { inSettings } from '../shared/settings/open'
import { Suspense, useEffect, useId, useMemo, useRef, useState, useSyncExternalStore, type ComponentType, type CSSProperties, type ReactNode } from 'react'
import { Link, Navigate, useLocation, useNavigate } from 'react-router-dom'
import '../shared/settings/settings.css'
import '../shared/settings/menu/menu.css'
import './shell.css'
import { bidi, t, tx } from '../../i18n'
import * as icons from '../../icons'
import { IconClose, IconInfo, IconLeft, IconLogout, IconRight, IconSearch, IconUsers } from '../../icons'
import { resolve } from '../../sdui/routes'
import type { MenuRow } from '../../sdui/settingsMenu'
import { Button, IconButton, LinkButton } from '../../ui/Button'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { getAppChoices, getMyLimits, getSettings, listCrashes, listModules, listViews, markCrashSeen, type Account, type Settings as ServerSettings } from '../api/client.generated'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { useMe, useSession } from '../session'
import { useTitle } from '../ui/a11y'
import { Brand, BrandMark, NotFound, Spinner } from '../ui/parts'
import { ProfilePicture, shownName } from '../profiles'
import { roleName } from '../roles'
import { why } from '../words'
import { leaveTvMode } from '../../tvmode/mode'
import type { SearchEntry } from './form/search'
import { MODULE_ROWS, moduleAddress, offFor, redirect, type ModuleHere } from './places'
import { isOpen, menuFor, ownSlug, type Facts } from './menu'
import { BY_ROW, PAGES } from './pages'
import { find, type Findable } from './search'
import { useTvMode } from '../../tvmode/mode'
import { BackToTv } from './TvMode'

const SLUGS = new Set(PAGES.map((p) => p.slug))
// Addresses outside Settings that this app draws itself.
const APP_ROUTES = new Set(['/pair', '/away', '/help', '/design'])
// Rows whose screen here isn't at the menu's address: the remote and watch parties are pages of their own, for everyone.
const ELSEWHERE: Record<string, string> = { remoteControl: '/remote', watchParty: '/party' }
// What this app can do, for the rows that are only for apps that can.
const HAS = ['looks', 'layoutEditor', 'remote', 'parties', 'moduleSettings']
const GAMES = 'wittyplay'

// Where a row of the menu leads in this app: a page of its own, one of the app's other screens, or a page the server
// draws. Nothing, when this app can't open it.
function where(row: MenuRow, me: Account, here: ModuleHere[]): string {
  if (Object.hasOwn(MODULE_ROWS, row.id)) return moduleAddress(row.id, here)
  if (Object.hasOwn(ELSEWHERE, row.id)) return ELSEWHERE[row.id]
  const slug = ownSlug(row, BY_ROW, SLUGS)
  if (slug) {
    if (!PAGES.find((p) => p.slug === slug)!.shown(me)) return ''
    const part = (row.path || '').split('#')[1]
    return `/settings/${slug}${BY_ROW[row.id] ? '#' + row.id : part ? '#' + part : ''}`
  }
  const path = (row.path || '').split('#')[0]
  if (!path || path.startsWith('/settings')) return ''
  if (APP_ROUTES.has(path)) return inSettings(path)
  const at = resolve(path)
  return at && at.kind === 'page' && at.page ? path : ''
}

const iconOf = (name: string): ReactNode => { const Icon = (icons as unknown as Record<string, ComponentType | undefined>)['Icon' + name]; return Icon ? <Icon /> : <IconInfo /> }

type MenuLine = { id: string; to: string; title: string; icon: ReactNode; tint: string }
type MenuPart = { id: string; title: string; rows: MenuLine[] }

function menuOf(me: Account, facts: Facts, here: ModuleHere[]): MenuPart[] {
  const parts: MenuPart[] = menuFor(facts, (row) => where(row, me, here)).map(({ group, rows }) => ({
    id: group.id, title: tx(group.title), rows: rows.map(({ row, to }) => ({ id: row.id, to, title: tx(row.title), icon: iconOf(row.icon), tint: row.tint || 'var(--accent)' })),
  }))
  // Pages the menu has no row for join the group they name, after its rows.
  for (const p of PAGES) {
    if (!p.group || !p.shown(me)) continue
    const line = { id: p.slug, to: '/settings/' + p.slug, title: p.title(), icon: iconOf(p.icon || 'Tune'), tint: 'var(--accent)' }
    const part = parts.find((g) => g.id === p.group)
    if (part) part.rows.push(line); else parts.push({ id: p.group, title: t('More'), rows: [line] })
  }
  return parts
}

// Where the menu is a page of its own: on a phone, below this width.
const NARROW = '(max-width: 760px)'
const watchNarrow = (changed: () => void) => { const q = matchMedia(NARROW); q.addEventListener('change', changed); return () => q.removeEventListener('change', changed) }
const useNarrow = () => useSyncExternalStore(watchNarrow, () => matchMedia(NARROW).matches)

function RowLink({ r, on, picked }: { r: MenuLine; on: boolean; picked?: () => void }) {
  return (
    <Link to={r.to} className={'sm-row' + (on ? ' on' : '')} aria-current={on ? 'page' : undefined} onClick={picked}>
      <span className="sm-ic" style={{ '--tint': r.tint } as CSSProperties} aria-hidden="true">{r.icon}</span>
      <span className="sm-name">{r.title}</span>
      <IconRight className="sm-go" />
    </Link>
  )
}

// The rows this person may open, in the menu's groups.
function Rows({ menu, variant }: { menu: MenuPart[]; variant: 'nav' | 'list' }) {
  const { pathname, hash } = useLocation()
  const every = menu.flatMap((g) => g.rows.map((r) => r.to))
  return (
    <div className={'sm-groups sm-' + variant}>
      {menu.map((g) => (
        <section key={g.id} className="sm-group" aria-label={g.title}>
          <h2 className="sm-group-h" aria-hidden="true">{g.title}</h2>
          <div className="sm-rows">{g.rows.map((r) => <RowLink key={r.id} r={r} on={isOpen(r.to, pathname, hash, every)} />)}</div>
        </section>
      ))}
    </div>
  )
}

// The menu as it is now: what the owner turned off or this profile may not do hides its rows, and a module's rows are
// there while the module is. Until that is known nothing of the server's is hidden: the pages themselves say no.
function useMenu() {
  const me = useMe()
  const { http } = useSession()
  const choices = useReload(() => getAppChoices(http))
  const limits = useReload(() => getMyLimits(http))
  const modules = useReload(async (): Promise<ModuleHere[]> => {
    // Everyone learns of the modules that bring views; only an administrator of the others.
    const [views, all] = await Promise.all([listViews(http), me.role === 'admin' ? listModules(http) : undefined])
    const pages = (id: string) => views.modules.find((v) => v.module === id)?.views.filter((v) => v.display === 'page').map((v) => v.name) ?? []
    const ids = all ? all.modules.filter((m) => m.enabled).map((m) => m.id) : views.modules.map((v) => v.module)
    return ids.map((id) => ({ id, pages: pages(id) }))
  })
  useChanges(['server'], choices.reload)
  useChanges(['me', 'accounts'], limits.reload)
  useChanges(['module'], modules.reload)
  const here = modules.value ?? []
  const has = here.some((m) => m.id === GAMES) ? [...HAS, 'games'] : HAS
  const off = offFor(me.role, limits.value?.features, choices.value?.shareLinks)
  return { menu: menuOf(me, { role: me.role, has, off }, here), modules: modules.value ?? (modules.failed ? [] : undefined) }
}

/** The same rows on a page of someone else's: TV mode's You. */
export function SettingsRows() {
  return <Rows menu={useMenu().menu} variant="list" />
}

type Found = Findable & { line: MenuLine }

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
function Menu({ menu, me, variant }: { menu: MenuPart[]; me: Account; variant: 'nav' | 'list' }) {
  const [query, setQuery] = useState('')
  const navigate = useNavigate()
  const id = useId()
  const box = useRef<HTMLInputElement>(null)
  const list = useRef<HTMLDivElement>(null)
  const entries = useEntries(!!query.trim(), me.role === 'admin')
  const all = useMemo<Found[]>(() => {
    const seen = new Set<string>()
    const out: Found[] = []
    for (const g of menu) for (const r of g.rows) {
      const slug = /^\/settings\/([a-z0-9-]+)/.exec(r.to)?.[1]
      const page = slug ? PAGES.find((p) => p.slug === slug) : undefined
      out.push({ line: r, group: g.title, words: page && !seen.has(page.slug) ? `${page.title()} ${page.words?.() ?? ''}` : '' })
      if (page) seen.add(page.slug)
    }
    // Pages that have no row of their own are found too.
    for (const p of PAGES) if (p.slug !== 'open' && !seen.has(p.slug) && p.shown(me)) out.push({ line: { id: p.slug, to: '/settings/' + p.slug, title: p.title(), icon: iconOf(p.icon || 'Tune'), tint: 'var(--accent)' }, group: '', words: p.words?.() ?? '' })
    for (const e of entries) {
      const p = PAGES.find((x) => x.slug === e.page)
      if (p?.shown(me)) out.push({ line: { id: 's-' + e.id, to: `/settings/${p.slug}#${e.id}`, title: e.title(), icon: iconOf(p.icon || 'Tune'), tint: 'var(--accent)' }, group: p.title(), words: e.desc?.() ?? '' })
    }
    return out
  }, [menu, me, entries])
  const found = query.trim() ? find(all, query) : null
  return (
    <>
      <form className="set-search" role="search" onSubmit={(e) => { e.preventDefault(); if (found?.length) { navigate(found[0].line.to); setQuery('') } }}>
        <label htmlFor={id} className="sr-only">{t('Search settings')}</label>
        <IconSearch size={16} aria-hidden="true" />
        <input ref={box} id={id} type="search" value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t('Search settings')} autoComplete="off" spellCheck={false}
          onKeyDown={(e) => {
            if (e.key === 'Escape' && query) { e.preventDefault(); setQuery('') }
            if (e.key === 'ArrowDown' && found?.length) { e.preventDefault(); list.current?.querySelector('a')?.focus() }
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
            const links = [...e.currentTarget.querySelectorAll('a')]
            const at = links.indexOf(document.activeElement as HTMLAnchorElement) + (e.key === 'ArrowDown' ? 1 : -1)
            if (at < 0) box.current?.focus(); else links[at]?.focus()
          }}>
            <section className="sm-group" aria-label={t('Found')}>
              <div className="sm-rows">{found.map((f) => <RowLink key={f.line.id} r={f.line} on={false} picked={() => setQuery('')} />)}</div>
            </section>
          </div>
        ) : <p className="set-search-none muted">{t('Nothing in Settings matches “{query}”.', { query: query.trim() })} <Link to={`/help?q=${encodeURIComponent(query.trim())}`}>{t('Search Help')}</Link></p>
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
      <div className="sm-person-sub"><bdi>@{me.name}</bdi> · {roleName(me.role)}</div>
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
          <span><bdi>{window.location.origin}</bdi></span>
          {server.fingerprint && <small>{t('Server fingerprint {fingerprint}', { fingerprint: bidi(server.fingerprint) })}</small>}
        </div>
      </div>
      {signOut && <div className="sm-server-actions"><SignOut /></div>}
    </section>
  )
}

// A crash an administrator hasn't looked at yet is pointed out on every page of Settings. Asked again on leaving the
// logs page, where it may just have been dealt with.
function CrashNotice() {
  const { http } = useSession()
  const [unseen, setUnseen] = useState<string[]>([])
  useEffect(() => {
    let live = true
    // Without the list there is nothing to point out.
    listCrashes(http).then((l) => { if (live) setUnseen(l.crashes.filter((c) => !c.seen).map((c) => c.id)) }, () => undefined)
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

export default function Settings() {
  const me = useMe()
  const small = useNarrow()
  const tv = useTvMode()
  // Across the room a page has the whole screen, and the menu is a page of its own.
  const narrow = small || tv
  const { pathname, hash } = useLocation()
  const { menu, modules } = useMenu()
  const [, slug, ...rest] = pathname.split('/').filter(Boolean)
  const open = PAGES.find((p) => p.slug === slug)
  useTitle(open ? open.title() : t('Settings'))

  if (!slug) {
    // The menu as a page: who is signed in and every group, one column on a phone, two on a computer and a television.
    const wide = !small || tv
    const list = <Menu menu={menu} me={me} variant="list" />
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
  if (!open.shown(me)) return <Navigate to="/settings" replace />
  const Page = open.page
  return (
    <div className="app-settings">
      {!narrow && (
        <nav className="set-nav" aria-label={t('Settings')}>
          <p className="app-settings-title"><Link to="/settings">{t('Settings')}</Link></p>
          <Menu menu={menu} me={me} variant="nav" />
        </nav>
      )}
      <div className="set-main">
        {!tv && <BackToTv />}
        {small && !tv && <Link to="/settings" className="back-link"><IconLeft size={18} /><span>{t('Settings')}</span></Link>}
        {me.role === 'admin' && slug !== 'logs' && <CrashNotice />}
        <Suspense fallback={<Spinner />}><Page /></Suspense>
      </div>
    </div>
  )
}
