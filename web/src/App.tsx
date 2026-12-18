// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { lazy, Suspense, useEffect, useLayoutEffect, useMemo, useState, useSyncExternalStore, type CSSProperties } from 'react'
import { Link, Navigate, Route, Routes, useLocation, useNavigate } from 'react-router-dom'
import { AppProvider, ToastHost, useApp } from './state'
import { musicLibraryFor } from './pages/music/musicRoute'
import { ReminderWatcher } from './pages/tv/reminders'
import { api } from './api'
import { brandMark, servedBrandParts, setThemeModule, subscribeMark } from './theme'
import { moduleForPath } from './themeOverrides'
import { SduiRoute } from './sdui/useSdui'
import { PageSkeleton, Spinner, VersionTag } from './components/common'
import { shapeFor } from './ui/Surface'
import { PageNotFound } from './components/PageNotFound'
import { AudioProvider } from './audio/player'
import { SduiHostFromShell } from './shell/sduiHost'
import ConnectServer from './components/ConnectServer'
import Unreachable from './components/Unreachable'
import { usePageDocument } from './sdui/regions'
import FrameView from './sdui/frame/FrameView'
import type { Stop } from './sdui/frame/scene'
import { useFrame } from './sdui/frame/useFrame'
import { act, hrefFor } from './sdui/frame/act'
import type { Action, Menu } from './sdui/screens'
import { ModuleCards, ModuleFrame, ModuleRouteView, matchModuleRoute, takeoverFor, useModuleWeb } from './moduleRegistry'
import { PlayerDock } from './player/PlayerPage'
import { useDockTv } from './player/dock'
import { Announcer, useDialogs } from './a11y'
import LegalNote, { legalAckText } from './components/LegalNote'
import { KeyHelp } from './ui/KeyHelp'
import { ShellEditorHost } from './shell/ShellEditorHost'
import { AskHost } from './ui/Overlay'
import ScreenTimeWatch from './shell/ScreenTime'
import { ParentLimitsHost, ParentPinHost } from './shell/ParentPin'
import { loadUserPrefs, useUserPref } from './ui/userPrefs'
import { syncTilt } from './ui/tilt'
import { Scene } from './ui/Scene'
import { useNavPrefs, useServerNav } from './shell/useNav'
import { groupOf } from './shell/navModel'
import { arrangedMenu } from './sdui/frame/inputs'
import { IconTv } from './icons'
import { backToTvMode, cameFromTvMode, forgetTvReturn, useTvMode } from './tvmode/mode'
import { openedPath } from './pages/settings/open'
import RemoteHost from './remote/RemoteHost'
import { t, tx } from './i18n'

// The app's own screens: what stands in where a server-driven page gives way to one of them
// (sdui/native.ts), and the addresses no server-driven page answers.
const HomePage = lazy(() => import('./pages/HomePage'))
const AuthPage = lazy(() => import('./pages/AuthPage'))
const AwayPage = lazy(() => import('./pages/AwayPage'))
const PairPage = lazy(() => import('./pages/PairPage'))
const SharedPage = lazy(() => import('./pages/SharedPage'))
const DesignPage = lazy(() => import('./pages/DesignPage'))
const GapsReview = lazy(() => import('./spec/GapsReview'))
const HelpPage = lazy(() => import('./pages/HelpPage'))
const HelpPublicPage = lazy(() => import('./pages/HelpPage').then((m) => ({ default: m.HelpPublicPage })))
const LegalPublicPage = lazy(() => import('./pages/settings/Legal').then((m) => ({ default: m.LegalPublicPage })))
const WittyinfoStandalone = lazy(() => import('./wittyinfo/StandalonePage'))
const RadioStationPage = lazy(() => import('./pages/RadioLibrary').then((m) => ({ default: m.RadioStationPage })))
const WatchPage = lazy(() => import('./pages/creators/WatchPage'))
const FixMatches = lazy(() => import('./pages/FixMatches'))
const BrandPage = lazy(() => import('./pages/library/BrandPage'))
const ModulePage = lazy(() => import('./pages/ModulePage'))
const ReviewPage = lazy(() => import('./pages/ReviewPage'))
const CreatorPage = lazy(() => import('./pages/creators/ChannelsLibrary').then((m) => ({ default: m.CreatorPage })))
// Every other page comes when it is opened: the first screen a phone or an
// old TV has to load stays small. The player has its own (hls.js is large).
const LibraryPage = lazy(() => import('./pages/LibraryPage'))
const ItemPage = lazy(() => import('./pages/ItemPage'))
const ShowPage = lazy(() => import('./pages/ShowPage'))
const AlbumPage = lazy(() => import('./pages/AudioLibrary').then((m) => ({ default: m.AlbumPage })))
const ArtistPage = lazy(() => import('./pages/music/ArtistPage'))
const MusicShell = lazy(() => import('./pages/music/MusicShell'))
const ReaderPage = lazy(() => import('./pages/Reader'))
const SettingsPage = lazy(() => import('./pages/SettingsPage'))
const SearchPage = lazy(() => import('./pages/SearchPage'))
const YouPage = lazy(() => import('./pages/YouPage'))
const SetupWizard = lazy(() => import('./pages/SetupWizard'))
const PostUpdate = lazy(() => import('./pages/setup/PostUpdate'))
const PostUpdateWait = lazy(() => import('./components/PostUpdateWait'))
// TV is its own part of the app, loaded when someone goes there.
const GuidePage = lazy(() => import('./pages/tv/GuidePage'))
const RecordingsPage = lazy(() => import('./pages/tv/RecordingsPage'))
const SetsPage = lazy(() => import('./pages/tv/SetsPage'))
const ChannelsPage = lazy(() => import('./pages/tv/ChannelsPage'))
const TvPlayer = lazy(() => import('./pages/tv/TvPlayer'))
// The TV section's one stream, shared by the guide's preview and the watch view.
const TvHost = lazy(() => import('./pages/tv/TvHost'))
const tvFallback = <div className="center"><div className="spinner" /></div>
// TV mode's frame, loaded only when TV mode is on.
const TvFrame = lazy(() => import('./tvmode/TvFrame'))

export default function App() {
  useDialogs()
  return (
    <AppProvider>
      <Shell />
      <ToastHost />
      <ScreenTimeWatch />
      <AskHost />
      <ParentPinHost />
      <ParentLimitsHost />
      <KeyHelp />
      <ShellEditorHost />
      <Announcer />
    </AppProvider>
  )
}

function Shell() {
  const { user, loading, setupRequired, postUpdate, onboarding, needServer, unreachable, libraries } = useApp()
  const loc = useLocation()
  const tvMode = useTvMode()
  // A channel playing on in the mini player keeps the TV section's player (TvHost) going.
  const tvDocked = !!useDockTv()
  // Screens modules of API 5 draw themselves (moduleRegistry.tsx): a full-window one takes the
  // place of the app's frame, as the app's own players and WittyPlay's frame do.
  const moduleWeb = useModuleWeb()
  // A module's pages can be tinted differently from the rest (the theme engine's module overrides).
  const pageModule = moduleForPath(loc.pathname)
  useLayoutEffect(() => { setThemeModule(pageModule) }, [pageModule])
  useLayoutEffect(() => { if (user) loadUserPrefs(user.id) }, [user?.id]) // eslint-disable-line react-hooks/exhaustive-deps
  // A link someone was sent: no account, no app around it.
  if (loc.pathname.startsWith('/s/')) return <Suspense fallback={null}><Routes><Route path="/s/:token" element={<SharedPage />} /></Routes></Suspense>
  // The wittyinfo program's editor (cmd/wittyinfo): one file on this computer, no account.
  if (loc.pathname === '/wittyinfo-editor') return <Suspense fallback={<Spinner />}><WittyinfoStandalone /></Suspense>
  // The Legal page, for anyone: a shared link, the setup wizard and the sign-in screen lead here.
  if (loc.pathname === '/legal') return <Suspense fallback={<Spinner />}><LegalPublicPage /></Suspense>
  // Help, for anyone: stuck at the sign-in page or partway through setup is when it's needed most.
  const isHelp = loc.pathname === '/help' || loc.pathname.startsWith('/help/')
  if (isHelp && (needServer || (!loading && (!user || (onboarding && user.isAdmin))))) return <Suspense fallback={<Spinner />}><Routes><Route path="/help" element={<HelpPublicPage />} /><Route path="/help/:guide" element={<HelpPublicPage />} /></Routes></Suspense>
  // From away, for anyone: how a device away from home joins (the parts that make an invite wait for a sign-in).
  if (loc.pathname === '/away' && !loading && !user && !needServer && !setupRequired) return <Suspense fallback={<Spinner />}><AwayPage /></Suspense>
  if (unreachable) return <Unreachable />
  if (loading) return <div className="center"><div className="spinner" /></div>
  if (needServer) return <ConnectServer />
  if (!user) return setupRequired ? <Suspense fallback={<Spinner />}><SetupWizard /></Suspense> : <Suspense fallback={<Spinner />}><AuthPage /></Suspense>
  // Updated across a minor version: an administrator finishes setting it up at /setup/update before anyone can use it;
  // everyone else waits (docs/POST-UPDATE-SETUP.md). A module that broke later opens the same Modules step at /setup/modules.
  if (postUpdate && user.isAdmin && loc.pathname !== '/setup/update') return <Navigate to="/setup/update" replace />
  if (postUpdate && user.isAdmin) return <Suspense fallback={<Spinner />}><PostUpdate /></Suspense>
  if (postUpdate) return <Suspense fallback={<Spinner />}><PostUpdateWait /></Suspense>
  if (loc.pathname === '/setup/update') return <Navigate to="/" replace /> // already finished
  // First-time setup comes first: its own Modules step has the same address (/setup/modules, setup/plan.ts pathOf),
  // and the post-update page there left the wizard with no way to its Modules step.
  if (onboarding && user.isAdmin) return <Suspense fallback={<Spinner />}><SetupWizard /></Suspense>
  if (loc.pathname === '/setup/modules' && user.isAdmin) return <Suspense fallback={<Spinner />}><PostUpdate alone /></Suspense>
  // The player lives outside the page routes (see PlayerDock) so it can keep
  // playing as a mini player while the viewer browses.
  const isPlayer = loc.pathname.startsWith('/play/')
  const isReader = loc.pathname.startsWith('/read/')
  const isTvPlayer = loc.pathname.startsWith('/tv/watch/')
  const isTv = loc.pathname === '/tv' || loc.pathname.startsWith('/tv/')
  // A library of a kind a module draws itself goes to the module's own view of it (takeover).
  const libId = /^\/library\/(\d+)$/.exec(loc.pathname)?.[1]
  // A games library a module holds (a gaming PC's, console "rig") is of the kind "rig" here.
  const takenLib = libId ? libraries.find((l) => String(l.id) === libId) : undefined
  const takeover = libId ? takeoverFor(moduleWeb, takenLib?.type === 'games' && takenLib.console === 'rig' ? 'rig' : takenLib?.type, libId) : null
  if (takeover) return <Navigate to={takeover + loc.search} replace />
  const moduleFull = matchModuleRoute(moduleWeb, loc.pathname, ['fullscreen'])
  if (moduleFull) {
    return (
      <AudioProvider><SduiHostFromShell>
        <ModuleCards hold fallback={<Spinner />}><ModuleFrame match={moduleFull} fallback={<Spinner />} /></ModuleCards>
        <PlayerDock />
        <RemoteHost />
        {tvDocked && <Suspense fallback={null}><TvHost /></Suspense>}
        <ReminderWatcher />
      </SduiHostFromShell></AudioProvider>
    )
  }
  return (
    <AudioProvider><SduiHostFromShell>
      {!isTvPlayer && !isReader && !isPlayer && <Scene />}
      {isTvPlayer ? <Suspense fallback={tvFallback}><Routes><Route path="/tv/watch/:key" element={<TvPlayer />} /></Routes></Suspense>
        : isReader ? <Suspense fallback={<Spinner />}><Routes><Route path="/read/:id" element={<ReaderPage />} /></Routes></Suspense>
        : isPlayer ? null : tvMode ? <ModuleCards><Suspense fallback={<Spinner />}><TvFrame pages={<PageRoutes />} /></Suspense></ModuleCards> : <ModuleCards><AppFrame /></ModuleCards>}
      <PlayerDock />
      <RemoteHost />
      {(isTv || tvDocked) && <Suspense fallback={null}><TvHost /></Suspense>}
      <ReminderWatcher />
    </SduiHostFromShell></AudioProvider>
  )
}

// The frame's code didn't load (the network dropped, or a browser too old for WebAssembly): said where it is seen
// and read out, with a way to try again, and the menu's entries as plain links so every page can still be reached.
function FrameFailed({ menu, retry }: { menu: Menu | null; retry: () => void }) {
  return (
    <div className="frame-failed" role="alert">
      <p>{t("The app's menu didn't load.")} <button type="button" className="btn sm" onClick={retry}>{t('Try again')}</button></p>
      {!!menu?.items.length && (
        <nav aria-label={t('Menu')}><ul>{menu.items.filter((e) => e.route).map((e) => <li key={e.id}><Link to={e.route}>{e.label}</Link></li>)}</ul></nav>
      )}
    </div>
  )
}

// The page's frame: the menu and the regions around the page, laid out by witty-screens' Frame as every app lays
// them out (sdui/frame), in the look the server says, and painted over the page, which sits in what it leaves.
function AppFrame() {
  const { version, brandName, brandColouring, libraries } = useApp()
  const { nav: served } = useServerNav()
  const { prefs } = useNavPrefs()
  const nav = useMemo(() => served && arrangedMenu(served, prefs, (id) => {
    const lib = /^lib-(\d+)$/.exec(id)?.[1]
    return groupOf({ id, label: '', to: '', kind: lib ? libraries.find((l) => String(l.id) === lib)?.type : undefined }, prefs)
  }, (g) => tx(g)), [served, prefs, libraries])
  const doc = usePageDocument()
  const loc = useLocation()
  const go = useNavigate()
  const [tilt] = useUserPref('posterTilt', true)
  useEffect(() => { syncTilt(tilt) }, [tilt])
  const brandParts = useSyncExternalStore(subscribeMark, servedBrandParts)
  const mark = brandMark()
  const frame = useFrame(nav, doc, loc, { name: brandName, colouring: brandColouring, parts: brandParts, mark: mark && mark.kind !== 'image' ? mark.text || mark.shown : '' })
  const [top, right, bottom, left] = frame.insets
  // What choosing an entry does: the frame's action, carried out as a page's would be (sdui/frame/act.ts).
  const run = (a: Action | null) => act(a, { go: (to) => go(to), back: () => go(-1), open: (url) => { window.open(url, '_blank', 'noopener,noreferrer') } })
  const hrefOf = (s: Stop) => hrefFor(s.action as Action | undefined)
  return (
    <div className="app app-framed" data-experience={nav?.shell?.experience || undefined} data-nav-style={nav?.shell?.nav || undefined}
      style={{ '--frame-top': top + 'px', '--frame-right': right + 'px', '--frame-bottom': bottom + 'px', '--frame-left': left + 'px' } as CSSProperties}>
      <a className="skip-link" data-nav-skip href="#main">{t('Skip to content')}</a>
      {frame.scene && <FrameView scene={frame.scene} rightToLeft={frame.rightToLeft} onPick={(i) => run(frame.pick(i) as Action | null)} hrefOf={hrefOf} />}
      {frame.failed && <FrameFailed menu={nav} retry={frame.retry} />}
      <div className="main">
        <LegalAckBar />
        <PlainAwayBar />
        <TvReturnBar />
        <main className="content" id="main" data-nav-zone="stage" tabIndex={-1}>
          <Suspense fallback={<RouteSkeleton />}><PageRoutes /></Suspense>
          <LegalNote kind="general" className="legal-foot" />
          <footer className="page-foot"><VersionTag version={version} /></footer>
        </main>
      </div>
    </div>
  )
}

// While a page's code arrives: the shape of that page, not a spinner on an empty one.
function RouteSkeleton() {
  return <PageSkeleton shape={shapeFor(useLocation().pathname)} />
}

// Every page of the app, by its address. The usual frame and TV mode's frame both show them.
export function PageRoutes() {
  const loc = useLocation()
  const moduleWeb = useModuleWeb()
  const tvMode = useTvMode()
  // A page the Settings menu opens that has an address elsewhere (Sign in a TV, a module's own page): drawn inside
  // Settings, the menu beside it, as /settings/open/<its address> (pages/settings/open.ts). TV mode has a menu of its own.
  const opened = openedPath(loc.pathname)
  if (opened && (tvMode || opened === '/settings' || opened.startsWith('/settings/'))) return <Navigate to={opened + loc.search + loc.hash} replace />
  if (opened) return <SettingsPage page={<Routes location={{ ...loc, pathname: opened }}><Route path="*" element={<PageRoutesAt />} /></Routes>} />
  // A module's screen at an address under Settings is inside Settings too, not a page without its menu.
  const settingsModule = !tvMode && loc.pathname.startsWith('/settings/') ? matchModuleRoute(moduleWeb, loc.pathname, ['app']) : null
  if (settingsModule) return <SettingsPage page={<ModuleRouteView match={settingsModule} fallback={<RouteSkeleton />} />} />
  return <PageRoutesAt />
}

function PageRoutesAt() {
  // A page a module of API 5 draws inside the app's frame comes before the app's own.
  const moduleWeb = useModuleWeb()
  const loc = useLocation()
  const { libraries } = useApp()
  // A TV-frame screen is a module's only in TV mode, as the app's own TV screens are.
  const moduleRoute = matchModuleRoute(moduleWeb, loc.pathname, useTvMode() ? ['app', 'tv'] : ['app'])
  if (moduleRoute) return <ModuleRouteView match={moduleRoute} fallback={<RouteSkeleton />} />
  // A music library, its albums and its artists: Music's own frame, kept while moving between them.
  const musicLib = musicLibraryFor(loc.pathname, libraries)
  if (musicLib) return <Suspense fallback={<RouteSkeleton />}><MusicShell lib={musicLib} /></Suspense>
  return (
    <Routes>
      <Route path="/" element={<SduiRoute fallback={<HomePage />} loading={<RouteSkeleton />} />} />
      <Route path="/library/:id" element={<SduiRoute fallback={<LibraryPage />} loading={<RouteSkeleton />} />} />
      <Route path="/item/:id" element={<SduiRoute fallback={<ItemPage />} loading={<RouteSkeleton />} />} />
      <Route path="/show/:id" element={<SduiRoute fallback={<ShowPage />} loading={<RouteSkeleton />} />} />
      <Route path="/album/:lib" element={<SduiRoute fallback={<AlbumPage />} loading={<RouteSkeleton />} />} />
      <Route path="/artist/:lib" element={<Suspense fallback={<Spinner />}><ArtistPage /></Suspense>} />
      <Route path="/radio/:id" element={<Suspense fallback={<Spinner />}><RadioStationPage /></Suspense>} />
      <Route path="/collections" element={<SduiRoute fallback={<NotFound />} />} />
      <Route path="/collections/:id" element={<SduiRoute fallback={<NotFound />} />} />
      <Route path="/person/:id" element={<SduiRoute fallback={<NotFound />} loading={<RouteSkeleton />} />} />
      <Route path="/review" element={<Suspense fallback={<Spinner />}><ReviewPage /></Suspense>} />
      <Route path="/watch/:id" element={<Suspense fallback={<Spinner />}><WatchPage /></Suspense>} />
      <Route path="/creator/:id" element={<Suspense fallback={<Spinner />}><CreatorPage /></Suspense>} />
      <Route path="/search" element={<SduiRoute fallback={<SearchPage />} loading={<RouteSkeleton />} />} />
      <Route path="/you" element={<YouPage />} />
      <Route path="/fix-matches" element={<Suspense fallback={<Spinner />}><FixMatches /></Suspense>} />
      <Route path="/brand/:kind/:name" element={<Suspense fallback={<Spinner />}><BrandPage /></Suspense>} />
      <Route path="/pair" element={<PairPage />} />
      <Route path="/away" element={<Suspense fallback={<Spinner />}><AwayPage /></Suspense>} />
      <Route path="/tv" element={<SduiRoute fallback={<Suspense fallback={tvFallback}><GuidePage /></Suspense>} loading={tvFallback} />} />
      {/* Places only a server with server-driven pages has: every library together, a kind of library together, a page of the owner's own. */}
      <Route path="/libraries" element={<SduiRoute fallback={<NotFound />} />} />
      <Route path="/music" element={<SduiRoute fallback={<NotFound />} />} />
      <Route path="/photos" element={<SduiRoute fallback={<NotFound />} />} />
      <Route path="/books" element={<SduiRoute fallback={<NotFound />} />} />
      <Route path="/games" element={<SduiRoute fallback={<NotFound />} />} />
      <Route path="/page/:id" element={<SduiRoute fallback={<NotFound />} />} />
      <Route path="/manage/*" element={<SduiRoute fallback={<NotFound />} />} />
      <Route path="/tv/recordings" element={<Suspense fallback={tvFallback}><RecordingsPage /></Suspense>} />
      <Route path="/tv/channels/*" element={<Suspense fallback={tvFallback}><ChannelsPage /></Suspense>} />
      <Route path="/tv/sets/*" element={<Suspense fallback={tvFallback}><SetsPage /></Suspense>} />
      <Route path="/settings/*" element={<SettingsPage />} />
      <Route path="/m/:module/:page" element={<Suspense fallback={<Spinner />}><ModulePage /></Suspense>} />
      <Route path="/help" element={<Suspense fallback={<Spinner />}><HelpPage /></Suspense>} />
      <Route path="/help/:guide" element={<Suspense fallback={<Spinner />}><HelpPage /></Suspense>} />
      <Route path="/design" element={<DesignPage />} />
      <Route path="/design/gaps" element={<Suspense fallback={<Spinner />}><GapsReview /></Suspense>} />
      <Route path="/design/gaps/:key" element={<Suspense fallback={<Spinner />}><GapsReview /></Suspense>} />
      <Route path="*" element={<NotFound />} />
    </Routes>
  )
}

// An address that isn't a page: say so, with the way home, rather than landing somewhere unexplained.
const NotFound = PageNotFound

// PlainAwayBar: while the owner lets the internet in unencrypted, administrators
// see it on every page, in the words Settings, Remote Access uses. It can't be
// dismissed: it goes when the setting does.
function PlainAwayBar() {
  const { user } = useApp()
  const [warning, setWarning] = useState('')
  useEffect(() => {
    if (!user?.isAdmin) { setWarning(''); return }
    const load = () => api.get<{ plainAwayWarning?: string }>('/status').then((s) => setWarning(s.plainAwayWarning || '')).catch(() => {})
    load()
    const timer = setInterval(() => { if (!document.hidden) load() }, 60000)
    window.addEventListener('wms-remote-changed', load)
    return () => { clearInterval(timer); window.removeEventListener('wms-remote-changed', load) }
  }, [user?.isAdmin])
  if (!warning) return null
  return (
    <div className="legal-ack-bar plain-away-bar" role="region" aria-label={t('Security warning')}>
      <p><b>{t('Warning:')}</b> {tx(warning)} <Link to="/settings/remote">{t('Remote access')}</Link></p>
    </div>
  )
}

// LegalAckBar: the first-run notice, for an administrator who never went through
// the setup wizard's tick-box. Once, and it doesn't stop anyone doing anything.
function LegalAckBar() {
  const { legalAck, setLegalAck } = useApp()
  if (legalAck) return null
  const understood = () => { setLegalAck(true); api.post('/legal/acknowledge').catch(() => {}) }
  return (
    <div className="legal-ack-bar" role="region" aria-label={t('Legal notice')}>
      <p>{legalAckText()} <Link to="/settings/legal#your-content">{t('Legal')}</Link></p>
      <button className="btn sm primary" onClick={understood}>{t('Understood')}</button>
    </div>
  )
}

// TvReturnBar: after Leave TV mode on a screen TV mode sends to the normal layout (docs/TV-MODE.md), the way
// back, until it's taken or dismissed. Only on the computer that left it.
function TvReturnBar() {
  const [shown, setShown] = useState(cameFromTvMode)
  if (!shown) return null
  return (
    <div className="legal-ack-bar tv-return-bar" role="region" aria-label={t('TV mode')}>
      <IconTv aria-hidden="true" />
      <p>{t('You left TV mode to change this page. Go back when you’re done.')}</p>
      <button className="btn sm primary" onClick={() => { setShown(false); backToTvMode() }}>{t('Back to TV mode')}</button>
      <button className="btn sm ghost" onClick={() => { setShown(false); forgetTvReturn() }}>{t('Stay out of TV mode')}</button>
    </div>
  )
}
