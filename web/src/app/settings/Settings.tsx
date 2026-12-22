// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { Suspense, useId, useMemo, useState, useSyncExternalStore, type ComponentType, type CSSProperties, type ReactNode } from 'react'
import { Link, Navigate, useLocation, useNavigate } from 'react-router-dom'
import '../shared/settings/settings.css'
import '../shared/settings/menu/menu.css'
import './shell.css'
import { t, tx } from '../../i18n'
import * as icons from '../../icons'
import { IconInfo, IconLeft, IconRight, IconSearch } from '../../icons'
import { resolve } from '../../sdui/routes'
import type { MenuRow } from '../../sdui/settingsMenu'
import { getAppChoices, type Account } from '../api/client.generated'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { useMe, useSession } from '../session'
import { useTitle } from '../ui/a11y'
import { NotFound, Spinner } from '../ui/parts'
import { isOpen, menuFor, ownSlug, type Facts } from './menu'
import { BY_ROW, PAGES } from './pages'
import { find, type Findable } from './search'
import { useTvMode } from '../../tvmode/mode'
import { BackToTv } from './TvMode'

const SLUGS = new Set(PAGES.map((p) => p.slug))
// Addresses outside Settings that this app draws itself.
const APP_ROUTES = new Set(['/pair', '/away', '/help', '/design'])
// What this app can do, for the rows that are only for apps that can.
const HAS = ['looks', 'layoutEditor', 'remote', 'parties', 'moduleSettings']

// Where a row of the menu leads in this app: a page of its own, one of the app's other screens, or a page the server
// draws. Nothing, when this app can't open it.
function where(row: MenuRow, me: Account): string {
  const slug = ownSlug(row, BY_ROW, SLUGS)
  if (slug) {
    if (!PAGES.find((p) => p.slug === slug)!.shown(me)) return ''
    const part = (row.path || '').split('#')[1]
    return `/settings/${slug}${BY_ROW[row.id] ? '#' + row.id : part ? '#' + part : ''}`
  }
  const path = (row.path || '').split('#')[0]
  if (!path || path.startsWith('/settings')) return ''
  if (APP_ROUTES.has(path)) return path
  const at = resolve(path)
  return at && at.kind === 'page' && at.page ? path : ''
}

const iconOf = (name: string): ReactNode => { const Icon = (icons as unknown as Record<string, ComponentType | undefined>)['Icon' + name]; return Icon ? <Icon /> : <IconInfo /> }

type MenuLine = { id: string; to: string; title: string; icon: ReactNode; tint: string }
type MenuPart = { id: string; title: string; rows: MenuLine[] }

function menuOf(me: Account, facts: Facts): MenuPart[] {
  const parts: MenuPart[] = menuFor(facts, (row) => where(row, me)).map(({ group, rows }) => ({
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

/** The same rows on a page of someone else's: TV mode's You. */
export function SettingsRows() {
  const me = useMe()
  return <Rows menu={menuOf(me, { role: me.role, has: HAS })} variant="list" />
}

type Found = Findable & { line: MenuLine }

// The menu, with a search above it that finds a page by its name or by what is on it. Enter opens the first one found.
function Menu({ menu, me, variant }: { menu: MenuPart[]; me: Account; variant: 'nav' | 'list' }) {
  const [query, setQuery] = useState('')
  const navigate = useNavigate()
  const id = useId()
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
    for (const p of PAGES) if (!seen.has(p.slug) && p.shown(me)) out.push({ line: { id: p.slug, to: '/settings/' + p.slug, title: p.title(), icon: iconOf(p.icon || 'Tune'), tint: 'var(--accent)' }, group: '', words: p.words?.() ?? '' })
    return out
  }, [menu, me])
  const found = query.trim() ? find(all, query) : null
  return (
    <>
      <form className="set-search" role="search" onSubmit={(e) => { e.preventDefault(); if (found?.length) { navigate(found[0].line.to); setQuery('') } }}>
        <label htmlFor={id} className="sr-only">{t('Search settings')}</label>
        <IconSearch size={16} aria-hidden="true" />
        <input id={id} type="search" value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t('Search settings')} autoComplete="off" spellCheck={false}
          onKeyDown={(e) => { if (e.key === 'Escape' && query) { e.preventDefault(); setQuery('') } }} />
      </form>
      <p className="sr-only" role="status">{found ? (found.length ? t('{n} found', { n: found.length }) : t('Nothing found')) : ''}</p>
      {found ? (
        found.length ? (
          <div className={'sm-groups sm-' + variant}>
            <section className="sm-group" aria-label={t('Found')}>
              <div className="sm-rows">{found.map((f) => <RowLink key={f.line.id} r={f.line} on={false} picked={() => setQuery('')} />)}</div>
            </section>
          </div>
        ) : <p className="set-search-none muted">{t('Nothing in Settings matches “{query}”.', { query: query.trim() })}</p>
      ) : <Rows menu={menu} variant={variant} />}
    </>
  )
}

export default function Settings() {
  const me = useMe()
  const { http } = useSession()
  const small = useNarrow()
  const tv = useTvMode()
  // Across the room a page has the whole screen, and the menu is a page of its own.
  const narrow = small || tv
  const { pathname } = useLocation()
  // What the owner turned off hides its rows. Until it is known nothing is hidden: the pages themselves say no.
  const choices = useReload(() => getAppChoices(http))
  useChanges(['server'], choices.reload)
  const off = choices.value && !choices.value.shareLinks ? ['sharing'] : []
  const menu = menuOf(me, { role: me.role, has: HAS, off })
  const [, slug, ...rest] = pathname.split('/').filter(Boolean)
  const open = PAGES.find((p) => p.slug === slug)
  useTitle(open ? open.title() : t('Settings'))
  // The first row that is a page of Settings.
  const first = menu.flatMap((g) => g.rows).find((r) => r.to.startsWith('/settings/'))?.to || '/settings/account'

  if (!slug) {
    // On a computer the menu stays beside the page, so the first page is the one to open. On a phone the menu is the page.
    if (!narrow) return <Navigate to={first} replace />
    return (
      <div className="sm-home">
        <h1 className="app-settings-title">{t('Settings')}</h1>
        <Menu menu={menu} me={me} variant="list" />
      </div>
    )
  }
  if (!open || (rest.length && !open.below)) return <NotFound />
  // A page this person can't open goes back to what they can.
  if (!open.shown(me)) return <Navigate to="/settings" replace />
  const Page = open.page
  return (
    <div className="app-settings">
      {!narrow && (
        <nav className="set-nav" aria-label={t('Settings')}>
          <p className="app-settings-title">{t('Settings')}</p>
          <Menu menu={menu} me={me} variant="nav" />
        </nav>
      )}
      <div className="set-main">
        {!tv && <BackToTv />}
        {small && !tv && <Link to="/settings" className="back-link"><IconLeft size={18} /><span>{t('Settings')}</span></Link>}
        <Suspense fallback={<Spinner />}><Page /></Suspense>
      </div>
    </div>
  )
}
