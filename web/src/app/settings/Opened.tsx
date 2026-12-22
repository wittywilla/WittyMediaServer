// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// /settings/open/<address> (WEB-424): a page whose address is elsewhere, drawn inside Settings so the menu stays beside
// it. What isn't drawn here goes to its own address.
import { lazy, Suspense } from 'react'
import { Navigate, useLocation } from 'react-router-dom'
import { resolve } from '../../sdui/routes'
import { InSettings, openedPath } from '../shared/settings/open'
import { Spinner } from '../ui/parts'

const ConnectDevice = lazy(() => import('../Away').then((m) => ({ default: m.ConnectDevice })))
const Help = lazy(() => import('../help/Help'))
const ScreenPage = lazy(() => import('../screens/ScreenPage'))

export function Opened() {
  const { pathname, search, hash } = useLocation()
  const path = openedPath(pathname)
  if (!path || path === '/' || path.startsWith('//') || path.split('/').some((p) => p === '.' || p === '..') || path === '/settings' || path.startsWith('/settings/')) {
    return <Navigate to="/settings" replace />
  }
  const own = path === '/pair' || path === '/away' ? <ConnectDevice /> : path === '/help' ? <Help /> : null
  // A module's page the server draws is named after its module; a module's view goes to its own address.
  const [, module, page = ''] = /^\/m\/([a-z0-9-]+)\/([a-z0-9-]+)$/.exec(path) ?? []
  const at = module && (page === module || page.startsWith(module + '-')) ? { kind: 'page', page, params: {} } : resolve(path, search)
  const drawn = own ?? (at && at.kind === 'page' && at.page ? <ScreenPage key={at.page} page={at.page} params={at.params ?? {}} /> : null)
  if (!drawn) return <Navigate to={path + search + hash} replace />
  return <InSettings.Provider value={true}><Suspense fallback={<Spinner />}>{drawn}</Suspense></InSettings.Provider>
}
