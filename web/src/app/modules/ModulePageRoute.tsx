// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { Navigate, useLocation, useParams } from 'react-router-dom'
import { t } from '../../i18n'
import { useReload } from '../forms'
import { useSession } from '../session'
import { LoadFailed, NotFound, Spinner } from '../ui/parts'
import { viewPath } from '../views/bridge'
import { loadViews } from '../views/catalog'
import { why } from '../words'
import { placeOf } from '../shared/settings/inside'
import { useMenus } from '../shared/settings/menus'

/**
 * /m/:module/:page, a page a module adds to the app. Where the module has a view of that name, the view host draws it;
 * else it is a server-drawn page at /page/:page. A name the module doesn't have, or a module that isn't on, shows that there is no page.
 */
export function ModulePageRoute() {
  const { module = '', page = '' } = useParams()
  const { search } = useLocation()
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => loadViews(http))
  const menus = useMenus()
  if (!/^[a-z0-9-]{1,64}$/.test(module) || !/^[a-z0-9-]{1,64}$/.test(page)) return <NotFound />
  if (!value) return failed ? <LoadFailed what={t('This page')} why={why(failed)} retry={reload} /> : <Spinner />
  // Only modules with views are listed; whether a page is there, and for whom, is the server's to say.
  const view = value.modules.find((m) => m.module === module)?.views.find((v) => v.name === page && v.display === 'page')
  if (view) {
    if (!menus) return <Spinner />
    // A view of the account or admin menu is Settings'.
    const entry = menus.find((m) => m.module === module && m.run.view === page)
    return <Navigate replace to={(entry && placeOf(entry).startsWith('/settings/') ? placeOf(entry) : viewPath(module, page)) + search} />
  }
  // A server-drawn page's address starts with its module's name, so no module can send someone to another's.
  return page === module || page.startsWith(module + '-') ? <Navigate replace to={'/page/' + page + search} /> : <NotFound />
}
