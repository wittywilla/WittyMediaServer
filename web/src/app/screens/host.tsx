// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The app's side of the renderer (sdui/host.tsx): who is signed in and the libraries, from the app's session and
// /api/v2, and the wire its pages come through. Of the slots, the app fills the
// guide's live preview.

import { lazy, Suspense, useMemo, type ReactNode } from 'react'
import { setWire } from '../../sdui/client'
import { SduiHostProvider, setAddresses, setSlots, type SduiHost } from '../../sdui/host'
import { listLibraries } from '../api/client.generated'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { useSession } from '../session'
import { AppLibraries } from './libraries'
import { useSongs } from './songs'
import { appWire } from './wire'
import { serverOrigin } from '../api/http.ts'

// Pictures come with the sign-in cookie, so an address is used as the server wrote it. An item's cover by its id isn't
// a route of /api/v2 (pictures have ids of their own), so a card without one shows its placeholder.
setAddresses({ media: (path) => path, poster: () => '', origin: serverOrigin })

const LivePreview = lazy(() => import('../player/LivePreview'))
const PlacedView = lazy(() => import('../views/PlacedView'))
const DetailExtras = lazy(() => import('./DetailExtras'))
const TitleCanvas = lazy(() => import('../canvas/slots').then((m) => ({ default: m.TitleCanvas })))
const AlbumCanvas = lazy(() => import('../canvas/slots').then((m) => ({ default: m.AlbumCanvas })))
setSlots({ moduleView: PlacedView, livePreview: (p) => <Suspense fallback={null}><LivePreview {...p} /></Suspense>, detailExtras: DetailExtras, titleCanvas: TitleCanvas, albumCanvas: AlbumCanvas, useSongs })

export function AppSduiHost({ children }: { children: ReactNode }) {
  const { http, me } = useSession()
  const { value, failed, reload } = useReload(() => listLibraries(http))
  useChanges(['libraries'], reload)
  const who = me?.id ?? ''
  // Set while drawing, not in an effect: the page inside asks for itself in its own effect, which runs first.
  useMemo(() => setWire(appWire(http, () => who)), [http, who])
  const host = useMemo<SduiHost>(() => ({
    user: me ? { id: me.id, name: me.displayName || me.name, admin: me.role === 'admin' } : null,
    libraries: (value?.libraries ?? []).map((l) => ({ id: l.id, name: l.name, type: l.kind })),
    who,
    // The app's player tells this once it plays audio (the players' own step).
    audio: { current: null, playing: false },
  }), [me, value, who])
  const libraries = useMemo(() => ({ list: value?.libraries ?? null, failed: !!failed, reload }), [value, failed, reload])
  return <AppLibraries.Provider value={libraries}><SduiHostProvider value={host}>{children}</SduiHostProvider></AppLibraries.Provider>
}
