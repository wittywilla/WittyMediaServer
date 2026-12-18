// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Which addresses are server-driven pages (sdui/routes.ts). The renderer loads only when one is opened, so the app's
// first screen stays small.

import { lazy, Suspense, type ReactNode } from 'react'
import { useLocation } from 'react-router-dom'
import { resolve } from '../../sdui/routes'
import { Spinner } from '../ui/parts'

// Only built in when the server draws pages, like ServerFrame (Frame.tsx).
const ScreenPage = __SERVER_SCREENS__ ? lazy(() => import('./ScreenPage')) : null

// The page at this address, or `fallback` where the address is no server page. It is drawn inside ServerFrame, whose
// host has set the wire. __SERVER_SCREENS__ is set where the app
// is built (vite.app.config.ts): false until the server draws pages (RS5), so the app doesn't ask it. The server embeds
// this app, so the two always ship together; RS5 sets it true and deletes the fallback pages in the same change.
export function ScreenRoute({ fallback }: { fallback: ReactNode }) {
  const loc = useLocation()
  const at = resolve(loc.pathname, loc.search)
  if (!ScreenPage || !at || at.kind !== 'page' || !at.page) return <>{fallback}</>
  return <Suspense fallback={<Spinner />}><ScreenPage page={at.page} params={at.params} /></Suspense>
}
