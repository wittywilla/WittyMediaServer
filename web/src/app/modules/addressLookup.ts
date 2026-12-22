// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Which module page owns an address the app has no route of its own for, from the places modules declare in their
// screens files (listModuleRoutes: only those this person may open). Pure.

import { resolve, type RouteRule } from '../../sdui/routes.ts'
import type { ModuleRouteList } from '../api/client.generated'

const variables = (route: string) => route.split('/').filter((part) => part.startsWith('{')).length

/** The declared places as address rules, those with more fixed parts first, so /a/new wins over /a/{item}. */
export function moduleRules(list: ModuleRouteList): RouteRule[] {
  return list.modules
    .flatMap((m) => m.routes)
    .filter((r) => r.pattern.startsWith('/') && !r.pattern.startsWith('//') && !!r.page)
    .map((r) => ({
      route: r.pattern,
      page: r.page,
      params: Object.fromEntries(Object.entries(r.params).filter((e): e is [string, string] => typeof e[1] === 'string')),
    }))
    .sort((a, b) => variables(a.route) - variables(b.route))
}

/** The page at this address and what it is given; null when no module has the address. */
export function moduleAddress(list: ModuleRouteList, pathname: string, search: string): { page: string; params: Record<string, string> } | null {
  const at = resolve(pathname, search, moduleRules(list))
  return at?.kind === 'page' && at.page ? { page: at.page, params: at.params } : null
}

/**
 * /tv/guide and /tv/recordings are names the server's address table gives to screens of an app's own, which this app
 * doesn't draw: where no module declares one as a page, the guide is on the Live TV page.
 */
export const isGuideAddress = (pathname: string): boolean => /^\/tv\/(guide|recordings)\/?$/.test(pathname)
