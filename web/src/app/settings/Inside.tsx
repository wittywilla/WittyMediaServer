// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// /settings/m/<entry>[/<page>] and /settings/v/<module>/<view>: what a module or the server put into the account or
// admin menu, inside Settings with the menu beside it, as every Settings page is. The server says who may see it.

import { lazy, Suspense } from 'react'
import { Link, Navigate, useLocation, useNavigate } from 'react-router-dom'
import { t } from '../../i18n'
import { IconLeft } from '../../icons'
import { resolve } from '../../sdui/routes'
import { useReload } from '../forms'
import { useMe, useSession } from '../session'
import { InSettings } from '../shared/settings/open'
import { useMenus } from '../shared/settings/menus'
import { ownerOf, pageAt, settingsAddress } from '../shared/settings/inside'
import { LoadFailed, NotFound, PageHead, Spinner } from '../ui/parts'
import { paramsFromSearch } from '../views/bridge'
import { loadViews } from '../views/catalog'
import { ViewFrame } from '../views/ViewFrame'
import { why } from '../words'
import '../views/views.css'

const ScreenPage = lazy(() => import('../screens/ScreenPage'))

export function InsidePage() {
  const { pathname, search } = useLocation()
  const me = useMe()
  const menus = useMenus()
  const at = pageAt(pathname)
  if (!at) return <Navigate to="/settings" replace />
  // Module channels are part of All modules now.
  if (at.page === 'manage-channels') return <Navigate to="/settings/modules" replace />
  // A page with a row of its own, opened from another's, is under its own.
  const own = menus ? ownerOf(at.page, menus, me.role) : ''
  if (own !== at.root && own.length > at.root.length && own.startsWith(at.root)) return <Navigate replace to={settingsAddress(at.page, own, search)} />
  const drawn = resolve('/page/' + encodeURIComponent(at.page), search)
  if (!drawn || drawn.kind !== 'page') return <NotFound />
  const above = menus?.find((m) => m.run.page === at.root)?.label
  return (
    <div className="set-server">
      {at.page !== at.root && (
        <Link className="back-link" to={settingsAddress(at.root, at.root)}><IconLeft size={18} /><span>{above ?? t('Back')}</span></Link>
      )}
      <InSettings.Provider value={true}>
        <Suspense fallback={<Spinner />}><ScreenPage key={at.page} page={at.page} params={drawn.params} /></Suspense>
      </InSettings.Provider>
    </div>
  )
}

export function InsideView() {
  const { pathname, search } = useLocation()
  const { http } = useSession()
  const go = useNavigate()
  const { value, failed, reload } = useReload(() => loadViews(http))
  const [, , moduleId = '', viewName = ''] = pathname.split('/').filter(Boolean)
  if (!value) return failed ? <LoadFailed what={t('This view')} why={why(failed)} retry={reload} /> : <Spinner />
  const module = value.modules.find((m) => m.module === moduleId)
  const view = module?.views.find((v) => v.name === viewName)
  if (!module || !view) return <NotFound />
  let params
  try { params = paramsFromSearch(search) } catch { return <NotFound /> }
  return (
    <div className="set-server">
      <PageHead title={view.title || view.name} />
      <ViewFrame key={pathname + search + value.mark} module={module} view={view} params={params} onClose={() => void go('/settings')} />
    </div>
  )
}
