// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the app adds around the server's Home: the welcome of a server with no libraries, the greeting, "Can't decide?"
// and the ways to the libraries' settings.

import { useCallback, useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { Link } from 'react-router-dom'
import { t, tn } from '../../i18n'
import { Button, LinkButton } from '../../ui/Button'
import { browseTitles, getPicturePath, getScan, type Item } from '../api/client.generated'
import { BASE } from '../api/http'
import { useChanges } from '../events'
import { LibraryForm } from '../libraries'
import { addLibrary } from '../scans'
import { useMe, useSession } from '../session'
import { IconPlus } from '../../icons'
import './screens.css'

const name = (me: ReturnType<typeof useMe>) => me?.displayName || me?.name || ''

export function Greeting() {
  const me = useMe()
  const who = name(me)
  const h = new Date().getHours()
  const words = h >= 5 && h < 12 ? (who ? t('Good morning, {name}', { name: who }) : t('Good morning'))
    : h >= 12 && h < 18 ? (who ? t('Good afternoon, {name}', { name: who }) : t('Good afternoon'))
    : who ? t('Good evening, {name}', { name: who }) : t('Good evening')
  return <p className="sdui-greet">{words}</p>
}

/** Before any library exists: an administrator adds one here, everyone else is told who can. */
export function Welcome({ added }: { added: () => void }) {
  const { http } = useSession()
  const me = useMe()
  const admin = me?.role === 'admin'
  const who = name(me)
  return (
    <div className="screen-welcome">
      <h1>{who ? t('Welcome, {name}! Let’s fill your server.', { name: who }) : t('Welcome! Let’s fill your server.')}</h1>
      <p className="muted">{admin
        ? t('Choose what kind of media you have, then point to the folder it’s in. Your files stay where they are; nothing is moved or changed. You can add more libraries any time.')
        : t('There’s nothing to watch, read or listen to yet. Whoever runs this server can add libraries in Settings, and they’ll appear here.')} <Link to="/help/getting-started">{t('Getting started')}</Link></p>
      {admin && <LibraryForm onSave={async (input) => { await addLibrary(http, input); added() }} />}
    </div>
  )
}

export function ShuffleCard({ play }: { play: (item: string) => void }) {
  const { http } = useSession()
  const [item, setItem] = useState<Item | null>(null)
  const roll = useCallback(() => {
    browseTitles(http, { sort: 'shuffle', limit: 1, titles: 'video', seed: Math.floor(Math.random() * 1e9) }).then((p) => setItem(p.items[0] ?? null), () => {})
  }, [http])
  useEffect(() => roll(), [roll])
  if (!item) return null
  const poster = item.pictures?.poster
  const facts = [item.year, item.runtimeMs ? tn('{count} minute', '{count} minutes', Math.round(item.runtimeMs / 60000)) : '', item.genres?.slice(0, 2).join(', ')].filter(Boolean).join(' · ')
  return (
    <section className="hub" aria-label={t('Can’t decide?')}>
      <div className="hub-head"><h2>{t('Can’t decide?')}</h2></div>
      <div className="screen-shuffle">
        {poster && <img src={BASE + getPicturePath(poster, { w: 240 })} alt="" loading="lazy" />}
        <div aria-live="polite">
          <h3><bdi>{item.title}</bdi></h3>
          <p className="muted">{facts}</p>
          <div className="screen-bar">
            <Button variant="primary" onClick={() => play(item.id)}>{item.progress?.positionMs && !item.progress.watched ? t('Resume') : t('Play')}</Button>
            <LinkButton to={'/item/' + encodeURIComponent(item.id)}>{t('Details')}</LinkButton>
            <Button variant="ghost" onClick={roll}>{t('Another')}</Button>
          </div>
        </div>
      </div>
    </section>
  )
}

/** The server's shuffle banner gives its place to ShuffleCard, so Customise moves and hides it as any section. */
export function ShufflePlace({ changed, play }: { changed: unknown; play: (item: string) => void }) {
  const marker = useRef<HTMLSpanElement | null>(null)
  const [box, setBox] = useState<HTMLElement | null>(null)
  useEffect(() => {
    const banner = marker.current?.parentElement?.querySelector<HTMLElement>('[data-node="shuffle"]')
    if (!banner) return
    const made = document.createElement('div')
    banner.before(made)
    banner.style.display = 'none'
    setBox(made)
    return () => { banner.style.display = ''; made.remove(); setBox(null) }
  }, [changed])
  return (<>
    <span ref={marker} hidden />
    {box && createPortal(<ShuffleCard play={play} />, box)}
  </>)
}

/** For an administrator, a tile that adds a library, at the end of Home's row of libraries (where the page has one). */
export function AddLibraryTile({ changed }: { changed: unknown }) {
  const marker = useRef<HTMLSpanElement | null>(null)
  const [box, setBox] = useState<HTMLElement | null>(null)
  useEffect(() => {
    let made: HTMLElement | null = null
    // The row is drawn a little after the page arrives, or when it comes near.
    const place = () => {
      if (made?.isConnected) return
      const tile = marker.current?.parentElement?.querySelector<HTMLElement>('[data-type="Card"][data-card-style="tile"][href^="/library/"]')
      const row = tile?.closest<HTMLElement>('[role="list"]')
      if (!row) return
      made = document.createElement('div')
      made.className = 'sdui-item screen-add'
      made.setAttribute('role', 'listitem')
      row.append(made)
      setBox(made)
    }
    place()
    const watch = new MutationObserver(place)
    if (marker.current?.parentElement) watch.observe(marker.current.parentElement, { childList: true, subtree: true })
    return () => { watch.disconnect(); made?.remove(); setBox(null) }
  }, [changed])
  return (<>
    <span ref={marker} hidden />
    {box && createPortal(<Link to="/settings/libraries" className="sdui-tile">
      <span className="sdui-tile-art"><span className="sdui-noart" aria-hidden="true"><IconPlus /></span></span>
      <span className="sdui-tile-txt"><b>{t('Add a library')}</b><span>{t('Another folder of media')}</span></span>
    </Link>, box)}
  </>)
}

/** Libraries, but nothing on Home yet. The words differ while a scan runs. */
export function EmptyHome({ libraries }: { libraries: string[] }) {
  const { http } = useSession()
  const me = useMe()
  const admin = me?.role === 'admin'
  const [scanning, setScanning] = useState(false)
  const key = libraries.join()
  const look = useCallback(() => {
    void Promise.all(libraries.map((id) => getScan(http, id).then((s) => s.scanning, () => false))).then((all) => setScanning(all.some(Boolean)))
  }, [http, key]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { look() }, [look])
  useChanges(['tasks', 'libraries'], look)
  return (
    <div className="screen-card" role="status">
      <h2>{scanning ? t('Reading your files') : t('Nothing to show yet')}</h2>
      <p className="muted">{scanning
        ? t('What’s in your folders appears here as it is read. The first time can take a while.')
        : admin ? t('Check that your libraries’ folders hold media, then scan them.') : t('Whoever runs this server can add media to it.')}</p>
      {admin && !scanning && <LinkButton to="/settings/libraries">{t('Open library settings')}</LinkButton>}
    </div>
  )
}
