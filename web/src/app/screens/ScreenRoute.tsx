// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Which addresses are server-driven pages (sdui/routes.ts and natives.ts), and which the app draws itself (browse/).
// Both load only when one is opened, so the app's first screen stays small.

import { lazy, Suspense, useContext, type ReactNode } from 'react'
import { Navigate, useLocation } from 'react-router-dom'
import { resolve, ROUTES } from '../../sdui/routes'
import { Moved } from '../shared/settings/menus'
import { videoKind } from '../browse/model.ts'
import { Spinner } from '../ui/parts'
import { useReload } from '../forms'
import { useSession } from '../session'
import { loadViews, worldFor } from '../views/catalog'
import { AppLibraries } from './libraries'
import { MORE_ROUTES, ownAddress, ownPage } from './natives'

const ScreenPage = lazy(() => import('./ScreenPage'))
const Review = lazy(() => import('../browse/Review').then((m) => ({ default: m.Review })))
const Watch = lazy(() => import('../browse/Watch').then((m) => ({ default: m.Watch })))
const CreatorPage = lazy(() => import('../browse/Creators').then((m) => ({ default: m.CreatorPage })))
const ChannelsLibrary = lazy(() => import('../browse/Creators').then((m) => ({ default: m.ChannelsLibrary })))
const ShortsLibrary = lazy(() => import('../browse/Shorts').then((m) => ({ default: m.ShortsLibrary })))

const later = (page: ReactNode) => <Suspense fallback={<Spinner />}>{page}</Suspense>

// A page a module has a world for (views/catalog.ts, worldFor) opens that instead. Without the list of views it is the page.
function Door({ page, kind, children }: { page: string; kind?: string; children: ReactNode }) {
  const { http } = useSession()
  const { value, failed } = useReload(() => loadViews(http))
  if (!value && !failed) return <Spinner />
  const world = value && worldFor(value, page, kind)
  return world ? <Navigate to={world} replace /> : <>{children}</>
}

// The page at this address, or `fallback` where the address is none. It is drawn inside ServerFrame, whose
// host has set the wire.
export function ScreenRoute({ fallback }: { fallback: ReactNode }) {
  const loc = useLocation()
  const { list, failed } = useContext(AppLibraries)
  // Fixing matches is a settings page here; the server's own pages for it are for other apps.
  const to = loc.pathname + loc.search
  if (ownAddress(to) !== to) return <Navigate to={ownAddress(to)} replace />
  // A TV module's own page for the look (its setup step leads there) is, here, the panel beside the live guide.
  if (/^\/page\/[a-z0-9]+-look\/?$/.test(loc.pathname)) return <Navigate to="/tv?look=1" replace />
  const own = ownPage(loc.pathname)
  if (own) return later(own.page === 'review' ? <Review /> : own.page === 'video' ? <Watch id={own.id} /> : <CreatorPage key={own.id} id={own.id} />)
  // A library's kind decides who draws it, so it is waited for.
  let games = false
  const library = /^\/library\/([^/]+)\/?$/.exec(loc.pathname)?.[1]
  if (library) {
    if (!list && !failed) return <Spinner />
    const found = list?.find((l) => l.id === library)
    const kind = videoKind(found?.kind)
    games = found?.kind === 'games'
    if (found && kind) return later(kind === 'shorts' ? <ShortsLibrary key={found.id} library={found} /> : <ChannelsLibrary key={found.id} library={found} />)
  }
  const at = resolve(loc.pathname, loc.search, [...MORE_ROUTES, ...ROUTES])
  if (!at || at.kind !== 'page' || !at.page) return <>{fallback}</>
  const drawn = later(<ScreenPage page={at.page} params={at.params} />)
  // Only a module's pages, whose names start with the module's, and a library of games can have a world.
  const shown = games || (loc.pathname.startsWith('/page/') && at.page.includes('-')) ? <Door key={at.page} page={at.page} kind={games ? 'games' : undefined}>{drawn}</Door> : drawn
  // A page of the account or admin menu is Settings', whatever address it was asked for at.
  return loc.pathname.startsWith('/page/') ? <Moved page={at.page} search={loc.search}>{shown}</Moved> : shown
}
