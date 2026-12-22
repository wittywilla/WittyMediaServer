// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Which addresses are server-driven pages (sdui/routes.ts). The renderer loads only when one is opened, so the app's
// first screen stays small.

import { lazy, Suspense, type ReactNode } from 'react'
import { Navigate, useLocation } from 'react-router-dom'
import { resolve } from '../../sdui/routes'
import { Spinner } from '../ui/parts'
import { ownAddress } from './natives'

const ScreenPage = lazy(() => import('./ScreenPage'))

// The page at this address, or `fallback` where the address is no server page. It is drawn inside ServerFrame, whose
// host has set the wire.
export function ScreenRoute({ fallback }: { fallback: ReactNode }) {
  const loc = useLocation()
  // Fixing matches is a settings page here; the server's own pages for it are for other apps.
  const to = loc.pathname + loc.search
  if (ownAddress(to) !== to) return <Navigate to={ownAddress(to)} replace />
  const at = resolve(loc.pathname, loc.search)
  if (!at || at.kind !== 'page' || !at.page) return <>{fallback}</>
  return <Suspense fallback={<Spinner />}><ScreenPage page={at.page} params={at.params} /></Suspense>
}
