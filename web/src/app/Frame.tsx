// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { ownAddress } from './screens/natives'
import { useLayoutShortcut } from './appearance/shortcut'
import { AudioKeeper } from './audio/AudioKeeper'
import { RestoreMusic } from './music/RestoreMusic'
import { useAppliedTheme } from './appearance/apply'
import { lazy, Suspense, useEffect, useRef, useSyncExternalStore } from 'react'
import { Navigate, Route, Routes, useLocation, useNavigate } from 'react-router-dom'
import { syncTilt } from '../ui/tilt'
import { toast } from '../ui/Toast'
import { loadUserPrefs, readUserPrefs, setPrefStore, useUserPref } from '../ui/userPrefs'
import { changeMyPreferences, getMyPreferences } from './api/client.generated'
import { Failed } from './api/http'
import { useChanges } from './events'
import { toChange, toChoices } from './preferences'
import { onDialogs, openDialogs } from './views/open'
import { useSession } from './session'
import { forgetViews, loadViews, lookAgain } from './views/catalog'
import { bump, forgetPages } from '../sdui/client'
import { ScreenRoute } from './screens/ScreenRoute'
import { useHeadingFocus } from './ui/a11y'
import { usePlace } from './ui/place'
import { PlayerHost } from './player/PlayerHost'
import { PlayRoute } from './player/ready'
import { useAccountLook } from './appearance/accountLook'
import { RemoteProvider } from './remote/RemoteProvider'
import { Spinner } from './ui/parts'
import { why } from './words'
import { useTvMode } from '../tvmode/mode'
import { useTvLook } from './tvLook'
import { canKeep, keptBefore, keptFor, setKeptFor } from './kept/flag'

const Settings = lazy(() => import('./settings/Settings'))
// TV mode's You tab.
const You = lazy(() => import('./tv/You'))
const Switch = lazy(() => import('./Switch'))
const DiscRoute = lazy(() => import('../player/disc/DiscRoute'))
// Notification cards, and what follows them.
const Notices = lazy(() => import('./notify/Notices'))
// The bell's list.
const NotificationsPage = lazy(() => import('./notify/NotificationsPage'))
// The guides.
const Help = lazy(() => import('./help/Help'))
const TodoLine = lazy(() => import('./TodoLine').then((m) => ({ default: m.TodoLine })))
// Only for accounts that can have time rules.
const ScreenTime = lazy(() => import('./ScreenTime').then((m) => ({ default: m.ScreenTime })))
const ConnectDevice = lazy(() => import('./Away').then((m) => ({ default: m.ConnectDevice })))
const RemotePage = lazy(() => import('./remote/RemotePage'))
// Reading, listening and looking: each comes when something of its kind is opened.
const ReadRoute = lazy(() => import('./read/ReadRoute').then((m) => ({ default: m.ReadRoute })))
const ListenRoute = lazy(() => import('./read/ListenRoute').then((m) => ({ default: m.ListenRoute })))
const PhotoRoute = lazy(() => import('./read/PhotoRoute').then((m) => ({ default: m.PhotoRoute })))
const DesignPage = lazy(() => import('./appearance/DesignPage').then((m) => ({ default: m.DesignPage })))
const ModulePageRoute = lazy(() => import('./modules/ModulePageRoute').then((m) => ({ default: m.ModulePageRoute })))
// An address the server's table doesn't have: a module's own, or nobody's.
const ModuleAddress = lazy(() => import('./modules/ModuleAddress').then((m) => ({ default: m.ModuleAddress })))
const CanvasStudioPage = lazy(() => import('./canvas/CanvasStudio').then((m) => ({ default: m.CanvasStudioPage })))
const SpecialsPage = lazy(() => import('./edit/Specials').then((m) => ({ default: m.SpecialsPage })))
const DailyMixPage = lazy(() => import('./music/DailyMix').then((m) => ({ default: m.DailyMixPage })))
const KaraokeAheadPage = lazy(() => import('./music/KaraokeAhead').then((m) => ({ default: m.KaraokeAheadPage })))
const MusicVideosPage = lazy(() => import('./music/MusicVideos').then((m) => ({ default: m.MusicVideosPage })))
const PartyPage = lazy(() => import('./together/PartyPage').then((m) => ({ default: m.PartyPage })))
const BrandPage = lazy(() => import('./edit/BrandPage').then((m) => ({ default: m.BrandPage })))
// The server's menu around every page; loaded after the app's first paint, so the renderer and the frame stay out of it.
const KeptPage = lazy(() => import('./kept/KeptPage'))
const KeptPlay = lazy(() => import('./kept/KeptPlayer'))
const ServerFrame = lazy(() => import('./screens/ServerFrame'))
// Making a link to a title for someone without an account.
const ShareRoute = lazy(() => import('./share/ShareRoute'))
// A module's view (API 7): a game's player, a dialog that gives folders, a module's own page.
const ViewRoute = lazy(() => import('./views/ViewRoute'))
// A module's dialog views, over the page: loaded only once one opens.
const ViewDialogs = lazy(() => import('./views/ViewDialogs').then((m) => ({ default: m.ViewDialogs })))
const StreamRoute = lazy(() => import('./player/PlayRoute').then((m) => ({ default: m.StreamRoute })))
const ModuleRoute = lazy(() => import('./player/PlayRoute').then((m) => ({ default: m.ModuleRoute })))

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

/**
 * Once this person's limits change, what is on the screen is asked for again: the menu, the open page and the open views.
 * What they may not have any more goes, and modules are told the new limits.
 */
function useLimits() {
  const { http } = useSession()
  // Read at the start, to know a change by.
  useEffect(() => { loadViews(http).catch(() => {}) }, [http])
  useChanges(['me'], () => {
    lookAgain(http).then((changed) => { if (changed) { forgetPages(); bump() } }, () => {})
  })
}

/** What this person keeps on this device goes on by itself: fetching, renewing, telling the server where they got to. */
function useKeeping() {
  const { http, me } = useSession()
  const id = me?.id
  useEffect(() => {
    if (!id || !canKeep() || !keptBefore()) return
    if (keptFor()?.account !== id) setKeptFor({ account: id, any: false })
    let keeper: typeof import('./kept/keeper') | undefined, left = false
    const look = () => void keeper?.lookAfter()
    // After the page itself.
    const timer = window.setTimeout(() => void import('./kept/keeper').then((k) => { if (!left) { keeper = k; return k.startKeeping(http, id) } }).catch(() => {}), 3000)
    window.addEventListener('online', look)
    const hourly = window.setInterval(look, 3600_000)
    return () => { left = true; window.clearTimeout(timer); window.clearInterval(hourly); window.removeEventListener('online', look); keeper?.stopKeeping() }
  }, [http, id])
}

/** The signed-in app: the server's menu (ServerFrame) around the page. */
export default function Frame({ arrived }: { arrived: boolean }) {
  const { http, me, signOut, refresh } = useSession()
  // A new name, or new colours for it, from this device or another.
  useChanges(['server'], () => void refresh())
  useChoices()
  // A library that came, went or has another name: the menu and the open page are asked for again.
  useChanges(['libraries'], () => { forgetPages(); bump() })
  // The modules' views are read again once a module changes.
  useChanges(['module'], () => forgetViews(http))
  useLimits()
  useKeeping()
  const here = useLocation().pathname
  const go = useNavigate()
  const tv = useTvMode()
  // The theme this person or the owner chose, on every page.
  useAppliedTheme()
  useAccountLook()
  useTvLook(here)
  useLayoutShortcut()
  const dialogs = useSyncExternalStore(onDialogs, openDialogs, openDialogs)
  // A page change moves focus to the new page's heading, as a full page load would start there.
  // Going back returns to where that page was left.
  useHeadingFocus(here, arrived, usePlace())
  if (!me) return null
  // Signed out, the address goes back to the start: at /sign-out, whoever signs in next would be signed out again.
  const out = () => signOut().then(() => { if (here === '/sign-out') void go('/', { replace: true }) }).catch((e) => {
    // A child's account kept on this device: a parent switches it with the PIN.
    if (e instanceof Failed && e.code === 'parents_pin') go('/switch')
    else toast(why(e), { tone: 'danger' })
  })
  return (
    <Suspense fallback={<Spinner />}>
      <ServerFrame>
        <RemoteProvider key={me.id}>
        <PlayerHost>
          <RestoreMusic key={'music-' + me.id} />
          <AudioKeeper key={'audio-' + me.id} />
          <Suspense fallback={null}><Notices key={me.id} /></Suspense>
          {me.role === 'admin' && !tv && here === '/settings' && <Suspense fallback={null}><TodoLine /></Suspense>}
          <Suspense fallback={<Spinner />}>
            <Routes>
              <Route path="settings/*" element={<Settings />} />
              <Route path="downloads" element={<KeptPage />} />
              <Route path="downloads/:item" element={<KeptPlay />} />
              <Route path="notifications" element={<NotificationsPage />} />
              <Route path="you" element={tv ? <You /> : <Navigate to="/settings/account" replace />} />
              <Route path="legal" element={<Navigate to="/settings/legal" replace />} />
              <Route path="help" element={<Help />} />
              <Route path="help/:guide" element={<Help />} />
              <Route path="away" element={<ConnectDevice />} />
              <Route path="pair" element={<ConnectDevice />} />
              <Route path="switch" element={<Switch />} />
              <Route path="remote" element={<RemotePage />} />
              <Route path="sign-out" element={<SignOut out={out} />} />
              <Route path="play/disc/:module/:item" element={<DiscRoute />} />
              <Route path="play/:item" element={<PlayRoute />} />
              <Route path="stream/:url" element={<StreamRoute />} />
              <Route path="play-module/:module" element={<ModuleRoute />} />
              <Route path="tv/look" element={<Navigate to="/tv?look=1" replace />} />
              <Route path="tv/watch/:key" element={<Navigate to={ownAddress(here)} replace />} />
              <Route path="modules/:module/tv/watch/:key" element={<Navigate to={ownAddress(here)} replace />} />
              <Route path="m/:module/:page" element={<ModulePageRoute />} />
              <Route path="review" element={<Navigate to="/settings/year" replace />} />
              <Route path="canvas/:item" element={<CanvasStudioPage />} />
              <Route path="specials/:item" element={<SpecialsPage />} />
              <Route path="music/videos" element={<MusicVideosPage />} />
              <Route path="music/karaoke" element={<KaraokeAheadPage />} />
              <Route path="music/daily/:library/:number" element={<DailyMixPage />} />
              <Route path="party" element={<PartyPage />} />
              <Route path="party/:code" element={<PartyPage />} />
              <Route path="design" element={<DesignPage />} />
              <Route path="read/:item" element={<ReadRoute />} />
              <Route path="listen/:item" element={<ListenRoute />} />
              <Route path="photo/:item" element={<PhotoRoute />} />
              <Route path="brand/:kind/:name" element={<BrandPage />} />
              <Route path="share/:items" element={<ShareRoute />} />
              <Route path="views/:module/:view" element={<ViewRoute />} />
              <Route path="*" element={<ScreenRoute fallback={<ModuleAddress />} />} />
            </Routes>
          </Suspense>
          {(me.role === 'kids' || me.role === 'guest') && <Suspense fallback={null}><ScreenTime key={me.id} /></Suspense>}
          {dialogs.length > 0 && <Suspense fallback={null}><ViewDialogs /></Suspense>}
        </PlayerHost>
        </RemoteProvider>
      </ServerFrame>
    </Suspense>
  )
}
