// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Which addresses are server-driven pages (sdui/routes.ts). The renderer loads only when one is opened, so the app's
// first screen stays small.

import { lazy, Suspense, type ReactNode } from 'react'
import { useLocation } from 'react-router-dom'
import { resolve } from '../../sdui/routes'
import type { ServerInfo } from '../api/client.generated'
import { useSession } from '../session'
import { Spinner } from '../ui/parts'

const ScreenPage = lazy(() => import('./ScreenPage'))

// Whether the server draws pages (renderScreen): it says so in GET /server's features. Until it does, the app doesn't
// ask, so a server that hasn't built renderScreen is never asked for what it can't answer.
export const SCREENS_FEATURE = 'screens'
export const drawsScreens = (server: ServerInfo) => !!(server as ServerInfo & { features?: string[] }).features?.includes(SCREENS_FEATURE)

// The page at this address, or `fallback` where the address is no server page, or the server doesn't draw pages.
export function ScreenRoute({ fallback }: { fallback: ReactNode }) {
  const loc = useLocation()
  const { server } = useSession()
  const at = resolve(loc.pathname, loc.search)
  if (!drawsScreens(server) || !at || at.kind !== 'page' || !at.page) return <>{fallback}</>
  return <Suspense fallback={<Spinner />}><ScreenPage page={at.page} params={at.params} fallback={fallback} /></Suspense>
}
