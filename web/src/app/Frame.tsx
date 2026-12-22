// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { lazy, Suspense, useEffect, useRef } from 'react'
import { Route, Routes, useLocation, useNavigate } from 'react-router-dom'
import { syncTilt } from '../ui/tilt'
import { toast } from '../ui/Toast'
import { loadUserPrefs, readUserPrefs, setPrefStore, useUserPref } from '../ui/userPrefs'
import { changeMyPreferences, getMyPreferences } from './api/client.generated'
import { Failed } from './api/http'
import { useChanges } from './events'
import { toChange, toChoices } from './preferences'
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

/** What this person chose about watching and playing, for the parts of the app that follow it: read on signing in, and again when it changes on another device or on the server's own page. */
function useChoices() {
  const { http, me } = useSession()
  const id = me?.id
  useEffect(() => {
    if (!id) return
    setPrefStore({
      load: async () => toChoices(await getMyPreferences(http)),
      save: async (name, value) => { const change = toChange(name, value); if (change) await changeMyPreferences(http, change) },
    })
    loadUserPrefs(id)
  }, [http, id])
  useChanges(['me'], readUserPrefs)
  const [tilt] = useUserPref('posterTilt', true)
  useEffect(() => { syncTilt(tilt) }, [tilt])
}

/** The signed-in app: the server's menu (ServerFrame) around the page. */
export default function Frame({ arrived }: { arrived: boolean }) {
  const { me, signOut, refresh } = useSession()
  // A new name, or new colours for it, from this device or another.
  useChanges(['server'], () => void refresh())
  useChoices()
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
