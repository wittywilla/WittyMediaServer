// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Which addresses are server-driven pages (sdui/routes.ts). The renderer loads only when one is opened, so the app's
// first screen stays small.

import { lazy, Suspense, type ReactNode } from 'react'
import { useLocation } from 'react-router-dom'
import { resolve } from '../../sdui/routes'
import { Spinner } from '../ui/parts'

const ScreenPage = lazy(() => import('./ScreenPage'))

// The page at this address, or `fallback` where the address is no server page. It is drawn inside ServerFrame, whose
// host has set the wire.
export function ScreenRoute({ fallback }: { fallback: ReactNode }) {
  const loc = useLocation()
  const at = resolve(loc.pathname, loc.search)
  if (!at || at.kind !== 'page' || !at.page) return <>{fallback}</>
  return <Suspense fallback={<Spinner />}><ScreenPage page={at.page} params={at.params} /></Suspense>
}
