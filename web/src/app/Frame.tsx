// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { lazy, Suspense, useEffect, useRef } from 'react'
import { Route, Routes, useLocation, useNavigate } from 'react-router-dom'
import { t } from '../i18n'
import { toast } from '../ui/Toast'
import { Failed } from './api/http'
import { useChanges } from './events'
import { useSession } from './session'
import { ScreenRoute } from './screens/ScreenRoute'
import { useHeadingFocus } from './ui/a11y'
import { PlayerHost } from './player/PlayerHost'
import { NotFound, Spinner } from './ui/parts'
import { why } from './words'

const Settings = lazy(() => import('./settings/Settings'))
const Switch = lazy(() => import('./Switch'))
const DiscRoute = lazy(() => import('../player/disc/DiscRoute'))
const PlayRoute = lazy(() => import('./player/PlayRoute'))
// The server's menu around every page; loaded after the app's first paint, so the renderer and the frame stay out of it.
const ServerFrame = lazy(() => import('./screens/ServerFrame'))

/** The native screen signOut (/sign-out, the menu's stock Sign out): signs out once, then the sign-in page shows. */
function SignOut({ out }: { out: () => Promise<void> }) {
  const once = useRef(false)
  useEffect(() => { if (!once.current) { once.current = true; void out() } }, [out])
  return <Spinner />
}

/** The signed-in app: the server's menu (ServerFrame) around the page. */
export default function Frame({ arrived }: { arrived: boolean }) {
  const { me, signOut, refresh } = useSession()
  // A new name, or new colours for it, from this device or another.
  useChanges(['server'], () => void refresh())
  const here = useLocation().pathname
  const go = useNavigate()
  // A page change moves focus to the new page's heading, as a full page load would start there.
  useHeadingFocus(here, arrived)
  if (!me) return null
  const out = () => signOut().catch((e) => {
    // A child's account kept on this device: a parent switches it with the PIN.
    if (e instanceof Failed && e.code === 'parents_pin') go('/switch')
    else toast(why(e), { tone: 'danger' })
  })
  return (
    <Suspense fallback={<Spinner />}>
      <ServerFrame>
        <PlayerHost>
          <Suspense fallback={<Spinner />}>
            <Routes>
              <Route path="settings/*" element={<Settings />} />
              <Route path="switch" element={<Switch />} />
              <Route path="sign-out" element={<SignOut out={out} />} />
              <Route path="play/disc/:module/:item" element={<DiscRoute />} />
              <Route path="play/:item" element={<PlayRoute />} />
              <Route path="*" element={<ScreenRoute fallback={<NotFound />} />} />
            </Routes>
          </Suspense>
        </PlayerHost>
      </ServerFrame>
    </Suspense>
  )
}
