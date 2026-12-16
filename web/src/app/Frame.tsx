// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { lazy, Suspense } from 'react'
import { Link, NavLink, Route, Routes, useLocation } from 'react-router-dom'
import { t } from '../i18n'
import { IconFilm, IconLogout, IconSettings } from '../icons'
import { Avatar } from '../ui/Avatar'
import { Menu, type MenuEntry } from '../ui/Menu'
import { toast } from '../ui/Toast'
import { listLibraries } from './api/client.generated'
import { useChanges } from './events'
import { useReload } from './forms'
import { kindName, roleName } from './roles'
import { useSession } from './session'
import { useHeadingFocus, useTitle } from './ui/a11y'
import { Brand, BrandMark, EmptyState, LoadFailed, NotFound, Spinner } from './ui/parts'
import { why } from './words'

const Settings = lazy(() => import('./settings/Settings'))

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
  const { server, me, signOut } = useSession()
  const here = useLocation().pathname
  // A page change moves focus to the new page's heading, as a full page load would start there.
  useHeadingFocus(here, arrived)
  if (!me) return null
  const shown = me.displayName || me.name
  const items: MenuEntry[] = [
    { key: 'settings', label: t('Settings'), icon: <IconSettings />, to: '/settings' },
    { kind: 'separator', key: 'sep' },
    { key: 'out', label: t('Sign out'), icon: <IconLogout />, onSelect: () => { signOut().catch((e) => toast(why(e), { tone: 'danger' })) } },
  ]
  return (
    <div className="app-frame">
      <a className="app-skip" href="#main">{t('Skip to content')}</a>
      <header className="app-bar">
        <Link to="/" className="app-brand"><BrandMark /><Brand name={server.name} /></Link>
        <nav className="app-links" aria-label={t('Main')}>
          <NavLink to="/settings" className="app-link"><IconSettings /><span>{t('Settings')}</span></NavLink>
        </nav>
        <Menu label={t('Account')} items={items} head={<><b>{shown}</b><span className="muted">{roleName(me.role)}</span></>} trigger={(props) => (
          <button type="button" {...props} className="avatar-btn" aria-label={t('{name}: account menu', { name: shown })}>
            <span className="avatar-name">{shown}</span>
            <Avatar name={shown} />
          </button>
        )} />
      </header>
      <main id="main" tabIndex={-1} className="app-content">
        <Suspense fallback={<Spinner />}>
          <Routes>
            <Route index element={<Home />} />
            <Route path="settings/*" element={<Settings />} />
            <Route path="*" element={<NotFound />} />
          </Routes>
        </Suspense>
      </main>
    </div>
  )
}
