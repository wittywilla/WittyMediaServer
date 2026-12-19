// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { lazy, Suspense, useSyncExternalStore } from 'react'
import { Link, NavLink, Route, Routes, useLocation, useNavigate } from 'react-router-dom'
import { t } from '../i18n'
import { IconFilm, IconLogout, IconSettings, IconUsers } from '../icons'
import { Menu, type MenuEntry } from '../ui/Menu'
import { toast } from '../ui/Toast'
import { listLibraries } from './api/client.generated'
import { Failed } from './api/http'
import { ProfilePicture, shownName } from './profiles'
import { useChanges } from './events'
import { onDialogs, openDialogs } from './views/open'
import { useReload } from './forms'
import { kindName, roleName } from './roles'
import { useSession } from './session'
import { forgetViews } from './views/catalog'
import { ScreenRoute } from './screens/ScreenRoute'
import { useHeadingFocus, useTitle } from './ui/a11y'
import { PlayerHost } from './player/PlayerHost'
import { Brand, BrandMark, LoadFailed, NotFound, Spinner } from './ui/parts'
import { EmptyState } from '../ui/EmptyState'
import { why } from './words'

const Settings = lazy(() => import('./settings/Settings'))
const Switch = lazy(() => import('./Switch'))
const DiscRoute = lazy(() => import('../player/disc/DiscRoute'))
// A module's view (API 7): a game's player, a dialog that gives folders, a module's own page.
const ViewRoute = lazy(() => import('./views/ViewRoute'))
// A module's dialog views, over the page: loaded only once one opens.
const ViewDialogs = lazy(() => import('./views/ViewDialogs').then((m) => ({ default: m.ViewDialogs })))
const PlayRoute = __SERVER_SCREENS__ ? lazy(() => import('./player/PlayRoute')) : null
const StreamRoute = __SERVER_SCREENS__ ? lazy(() => import('./player/PlayRoute').then((m) => ({ default: m.StreamRoute }))) : null
// Built in only once the server draws pages (__SERVER_SCREENS__): until then none of the renderer or its frame code
// is in the app the server embeds.
const ServerFrame = __SERVER_SCREENS__ ? lazy(() => import('./screens/ServerFrame')) : null

// Titles come with a later step of the Rust server, so Home says that, and lists what there is: the libraries.
function Home() {
  const { http, me } = useSession()
  useTitle(t('Home'))
  const { value, failed, reload } = useReload(() => listLibraries(http))
  useChanges(['libraries', 'me'], reload)
  const libraries = value?.libraries
  return (
    <div className="app-page">
      <h1>{t('Home')}</h1>
      <p className="app-lead">{t('Titles, and everything to watch and listen to, come with a later step of this server. For now, it lists your libraries.')}</p>
      {failed ? <LoadFailed what={t('Your libraries')} why={why(failed)} retry={reload} />
        : !libraries ? <Spinner />
        : libraries.length === 0 ? (
          <EmptyState icon={<IconFilm />} title={t('No libraries yet')}
            text={me?.role === 'admin' ? t('Add a library in Settings. The server doesn’t scan its folders yet.') : t('Whoever runs this server hasn’t added one you can open yet.')}
            action={me?.role === 'admin' ? <Link className="btn primary" to="/settings/libraries">{t('Add a library')}</Link> : undefined} />
        ) : (
          <section aria-labelledby="home-libraries">
            <h2 id="home-libraries">{t('Libraries')}</h2>
            <ul className="app-libs">
              {libraries.map((l) => <li key={l.id} className="app-lib"><b>{l.name}</b><span className="muted">{kindName(l.kind)}</span></li>)}
            </ul>
          </section>
        )}
    </div>
  )
}

/** The signed-in app: a simple bar along the top, and the page under it. */
export default function Frame({ arrived }: { arrived: boolean }) {
  const { http, server, me, signOut, refresh } = useSession()
  // A new name, or new colours for it, from this device or another.
  useChanges(['server'], () => void refresh())
  // The modules' views are read again once a module changes.
  useChanges(['module'], () => forgetViews(http))
  const here = useLocation().pathname
  const go = useNavigate()
  const dialogs = useSyncExternalStore(onDialogs, openDialogs, openDialogs)
  // A page change moves focus to the new page's heading, as a full page load would start there.
  useHeadingFocus(here, arrived)
  if (!me) return null
  const shown = shownName(me)
  const out = () => signOut().catch((e) => {
    // A child's account kept on this device: a parent switches it with the PIN.
    if (e instanceof Failed && e.code === 'parents_pin') go('/switch')
    else toast(why(e), { tone: 'danger' })
  })
  const items: MenuEntry[] = [
    { key: 'settings', label: t('Settings'), icon: <IconSettings />, to: '/settings' },
    { key: 'switch', label: t('Switch account'), icon: <IconUsers />, to: '/switch' },
    { kind: 'separator', key: 'sep' },
    { key: 'out', label: t('Sign out'), icon: <IconLogout />, onSelect: out },
  ]
  const routes = (
    <PlayerHost>
    <Suspense fallback={<Spinner />}>
      <Routes>
        <Route index element={<ScreenRoute fallback={<Home />} />} />
        <Route path="settings/*" element={<Settings />} />
        <Route path="switch" element={<Switch />} />
        <Route path="play/disc/:module/:item" element={<DiscRoute />} />
        {PlayRoute && <Route path="play/:item" element={<PlayRoute />} />}
        {StreamRoute && <Route path="stream/:url" element={<StreamRoute />} />}
        <Route path="views/:module/:view" element={<ViewRoute />} />
        <Route path="*" element={<ScreenRoute fallback={<NotFound />} />} />
      </Routes>
    </Suspense>
    {dialogs.length > 0 && <Suspense fallback={null}><ViewDialogs /></Suspense>}
    </PlayerHost>
  )
  // Once the server draws pages, its menu is the frame (ServerFrame); until then, the app's own bar.
  if (ServerFrame) return <Suspense fallback={<Spinner />}><ServerFrame>{routes}</ServerFrame></Suspense>
  return (
    <div className="app-frame">
      <a className="app-skip" href="#main">{t('Skip to content')}</a>
      <header className="app-bar">
        <Link to="/" className="app-brand"><BrandMark server={server} /><Brand server={server} /></Link>
        <nav className="app-links" aria-label={t('Main')}>
          <NavLink to="/settings" className="app-link"><IconSettings /><span>{t('Settings')}</span></NavLink>
        </nav>
        <Menu label={t('Account')} items={items} head={<><b>{shown}</b><span className="muted">{roleName(me.role)}</span></>} trigger={(props) => (
          <button type="button" {...props} className="avatar-btn" aria-label={t('{name}: account menu', { name: shown })}>
            <span className="avatar-name">{shown}</span>
            <ProfilePicture who={me} />
          </button>
        )} />
      </header>
      <main id="main" tabIndex={-1} className="app-content">
        {routes}
      </main>
    </div>
  )
}
