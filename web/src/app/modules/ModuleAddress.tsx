// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { lazy } from 'react'
import { Navigate, useLocation } from 'react-router-dom'
import { t } from '../../i18n'
import { listModuleRoutesPath, type ModuleRouteList } from '../api/client.generated'
import { useChanges } from '../events'
import { useReload } from '../forms'
import type { Place } from '../screens/ScreenPage'
import { useSession } from '../session'
import { LoadFailed, NotFound, Spinner } from '../ui/parts'
import { why } from '../words'
import { isGuideAddress, moduleAddress } from './addressLookup'
import { Moved } from '../shared/settings/menus'

const ScreenPage = lazy(() => import('../screens/ScreenPage'))

/** An address the app has no route of its own for: a module's page when one declares it, else not found. */
export function ModuleAddress({ layer }: { layer?: { pathname: string; search: string; place: Place } }) {
  const own = useLocation()
  const { pathname, search } = layer ?? own
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => http.json<ModuleRouteList>('GET', listModuleRoutesPath()))
  useChanges(['module'], reload)
  if (!value) return failed ? <LoadFailed what={t('This page')} why={why(failed)} retry={reload} /> : <Spinner />
  const at = moduleAddress(value, pathname, search)
  if (at) {
    const drawn = <ScreenPage key={at.page} page={at.page} params={at.params} place={layer?.place} />
    return layer ? drawn : <Moved page={at.page} search={search}>{drawn}</Moved>
  }
  return isGuideAddress(pathname) ? <Navigate replace to="/tv" /> : <NotFound />
}
