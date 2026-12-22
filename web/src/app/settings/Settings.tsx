// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { lazy, Suspense, useSyncExternalStore, type ComponentType, type CSSProperties, type ReactNode } from 'react'
import { Link, Navigate, NavLink, useLocation } from 'react-router-dom'
import '../../pages/settings/settings.css'
import '../../pages/settings/menu/menu.css'
import { t } from '../../i18n'
import { IconActivity, IconAudio, IconCheck, IconCopy, IconDownload, IconFile, IconFilm, IconFolder, IconGlobe, IconInfo, IconLeft, IconLibrary, IconLink, IconPerson, IconPlug, IconRefresh, IconRight, IconTune, IconUsers, IconWrench } from '../../icons'
import type { Account } from '../api/client.generated'
import { useMe } from '../session'
import { useTitle } from '../ui/a11y'
import { NotFound, Spinner } from '../ui/parts'
import { About, General } from './General'
import { DataFolder } from './DataFolder'
import { LegalSettings } from '../Legal'
import { Formats } from './Formats'
import { Language } from './Language'
import { Licenses } from './Licenses'
import { Libraries } from './Libraries'
import { Modules } from './modules/Modules'
import { LyricsAndKaraoke } from './Lyrics'
import { Matches } from './Matches'
import { People } from './People'
import { Quality } from './Quality'
import { Repair } from './Repair'
import { Reset } from './Reset'
import { Sharing } from './Sharing'
import { Tasks } from './Tasks'
import { YourAccount } from './YourAccount'

type Page = { slug: string; group: 'server' | 'people' | 'about'; title: () => string; icon: ReactNode; shown: (me: Account) => boolean; page: ComponentType; /** Has addresses below its own, which it answers itself. */ below?: true }
// Only an administrator opens it, and seldom: it comes when it's asked for.
const Logs = lazy(() => import('./logs/Logs'))
// Seldom opened, and with more to them than the rest.
const Backup = lazy(() => import('./Backup').then((m) => ({ default: m.Backup })))
const Updates = lazy(() => import('./Updates').then((m) => ({ default: m.Updates })))

type Page = { slug: string; group: 'server' | 'people' | 'about'; title: () => string; icon: ReactNode; shown: (me: Account) => boolean; page: ComponentType }

const admin = (me: Account) => me.role === 'admin'
// Adults look after kids' accounts, so they have a page of people too; kids and guests are looked after.
const looksAfter = (me: Account) => me.role === 'admin' || me.role === 'adult'

const PAGES: Page[] = [
  { slug: 'general', group: 'server', title: () => t('General'), icon: <IconTune />, shown: admin, page: General },
  { slug: 'libraries', group: 'server', title: () => t('Libraries'), icon: <IconLibrary />, shown: admin, page: Libraries },
  { slug: 'modules', group: 'server', title: () => t('Modules'), icon: <IconPlug />, shown: admin, page: Modules, below: true },
  { slug: 'lyrics', group: 'server', title: () => t('Lyrics and karaoke'), icon: <IconAudio />, shown: admin, page: LyricsAndKaraoke },
  { slug: 'matches', group: 'server', title: () => t('Fix matches'), icon: <IconCheck />, shown: admin, page: Matches },
  { slug: 'tasks', group: 'server', title: () => t('Tasks'), icon: <IconActivity />, shown: admin, page: Tasks },
  { slug: 'repair', group: 'server', title: () => t('Repair'), icon: <IconWrench />, shown: admin, page: Repair },
  { slug: 'reset', group: 'server', title: () => t('Reset'), icon: <IconRefresh />, shown: admin, page: Reset },
  { slug: 'logs', group: 'server', title: () => t('Logs'), icon: <IconFile />, shown: admin, page: Logs },
  { slug: 'backup', group: 'server', title: () => t('Backup'), icon: <IconCopy />, shown: admin, page: Backup },
  { slug: 'updates', group: 'server', title: () => t('Updates'), icon: <IconDownload />, shown: admin, page: Updates },
  { slug: 'data-folder', group: 'server', title: () => t('Data folder'), icon: <IconFolder />, shown: admin, page: DataFolder },
  { slug: 'people', group: 'people', title: () => t('People'), icon: <IconUsers />, shown: looksAfter, page: People },
  { slug: 'sharing', group: 'people', title: () => t('Share links'), icon: <IconLink />, shown: looksAfter, page: Sharing },
  { slug: 'account', group: 'people', title: () => t('Your account'), icon: <IconPerson />, shown: () => true, page: YourAccount },
  { slug: 'language', group: 'people', title: () => t('Language'), icon: <IconGlobe />, shown: () => true, page: Language },
  { slug: 'quality', group: 'people', title: () => t('Video quality'), icon: <IconFilm />, shown: () => true, page: Quality },
  { slug: 'about', group: 'about', title: () => t('About'), icon: <IconInfo />, shown: () => true, page: About },
  { slug: 'legal', group: 'about', title: () => t('Legal'), icon: <IconInfo />, shown: () => true, page: LegalSettings },
  { slug: 'formats', group: 'about', title: () => t('Supported formats'), icon: <IconInfo />, shown: () => true, page: Formats },
  { slug: 'licenses', group: 'about', title: () => t('Open-source licenses'), icon: <IconInfo />, shown: () => true, page: Licenses },
]

const groupName = (group: Page['group']) => group === 'server' ? t('Server') : group === 'people' ? t('People') : t('About')

// Where the menu is a page of its own, as the old app does: on a phone, below this width.
const NARROW = '(max-width: 760px)'
const watchNarrow = (changed: () => void) => { const q = matchMedia(NARROW); q.addEventListener('change', changed); return () => q.removeEventListener('change', changed) }
const useNarrow = () => useSyncExternalStore(watchNarrow, () => matchMedia(NARROW).matches)

// The pages this person may open, in groups.
function Rows({ pages, variant }: { pages: Page[]; variant: 'nav' | 'list' }) {
  const groups = (['server', 'people', 'about'] as const).map((g) => ({ g, pages: pages.filter((p) => p.group === g) })).filter((x) => x.pages.length)
  return (
    <div className={'sm-groups sm-' + variant}>
      {groups.map(({ g, pages }) => (
        <section key={g} className="sm-group" aria-label={groupName(g)}>
          <h2 className="sm-group-h" aria-hidden="true">{groupName(g)}</h2>
          <div className="sm-rows">
            {pages.map((p) => (
              <NavLink key={p.slug} to={'/settings/' + p.slug} className={({ isActive }) => 'sm-row' + (isActive ? ' on' : '')}>
                <span className="sm-ic" style={{ '--tint': 'var(--accent)' } as CSSProperties} aria-hidden="true">{p.icon}</span>
                <span className="sm-name">{p.title()}</span>
                <IconRight className="sm-go" />
              </NavLink>
            ))}
          </div>
        </section>
      ))}
    </div>
  )
}

// The menu as a page of its own.
function MenuPage({ pages }: { pages: Page[] }) {
  useTitle(t('Settings'))
  return (
    <div className="sm-home">
      <h1 className="app-settings-title">{t('Settings')}</h1>
      <Rows pages={pages} variant="list" />
    </div>
  )
}

export default function Settings() {
  const me = useMe()
  const narrow = useNarrow()
  const { pathname } = useLocation()
  const pages = PAGES.filter((p) => p.shown(me))
  const [, slug, ...rest] = pathname.split('/').filter(Boolean)
  const open = PAGES.find((p) => p.slug === slug)

  if (!slug) {
    // On a computer the menu stays beside the page, so the first page is the one to open. On a phone the menu is the page.
    if (!narrow) return <Navigate to={'/settings/' + pages[0].slug} replace />
    return <MenuPage pages={pages} />
  }
  if (!open || (rest.length && !open.below)) return <NotFound />
  // A page this person can't open goes back to what they can.
  if (!pages.includes(open)) return <Navigate to="/settings" replace />
  const Page = open.page
  return (
    <div className="app-settings">
      {!narrow && (
        <nav className="set-nav" aria-label={t('Settings')}>
          <p className="app-settings-title">{t('Settings')}</p>
          <Rows pages={pages} variant="nav" />
        </nav>
      )}
      <div className="set-main">
        {narrow && <Link to="/settings" className="back-link"><IconLeft size={18} /><span>{t('Settings')}</span></Link>}
        <Suspense fallback={<Spinner />}><Page /></Suspense>
      </div>
    </div>
  )
}
