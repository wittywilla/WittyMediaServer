// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the app adds around the server's Home: the welcome of a server with no libraries, the greeting, "Can't decide?"
// and the ways to the libraries' settings.

import { lazy, Suspense, useCallback, useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { t, tn } from '../../i18n'
import { Button, LinkButton } from '../../ui/Button'
import { browseTitles, getPicturePath, getScan, type Item } from '../api/client.generated'
import { BASE } from '../api/http'
import { useChanges } from '../events'
import { useMe, useSession } from '../session'
import type { Document, Node } from '../../sdui/screens'
import './screens.css'

// Fetched only where it is shown, so that Home does not carry the folder browser and its styles.
const AddLibrary = lazy(() => import('../AddLibrary').then((m) => ({ default: m.AddLibrary })))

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

/** Whether the server's home page already says its own heading (a page-title line): the app's greeting then stays away,
    so a home never greets twice. */
export function saysTitle(root: Node): boolean {
  if (root.type === 'Text' && (root.props as { role?: string } | undefined)?.role === 'pageTitle') return true
  return (root.children || []).some(saysTitle)
}

/** Before any library exists: an administrator adds one here, everyone else is told who can. */
export function Welcome({ added }: { added: () => void }) {
  const me = useMe()
  const admin = me?.role === 'admin'
  // A name is not broken at its hyphens.
  const who = name(me)?.replace(/-/g, '\u2011')
  return (
    <div className="screen-welcome">
      <h1>{who ? t('Welcome, {name}! Let’s fill your server.', { name: who }) : t('Welcome! Let’s fill your server.')}</h1>
      <p className="muted">{admin
        ? t('Choose what kind of media you have, then point to the folder it’s in. Your files stay where they are; nothing is moved or changed. You can add more libraries any time.')
        : t('There’s nothing to watch, read or listen to yet. Whoever runs this server can add libraries in Settings, and they’ll appear here.')}</p>
      <p><LinkButton variant={admin ? 'ghost' : 'primary'} to="/help/getting-started">{t('Getting started')}</LinkButton></p>
      {admin && <Suspense fallback={null}><AddLibrary onDone={added} /></Suspense>}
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
  // One place for as long as the page is open: a page that refreshes itself keeps the card, its title and the focus on it.
  const kept = useRef<{ made: HTMLElement; banner: HTMLElement | null } | null>(null)
  useEffect(() => {
    const banner = marker.current?.parentElement?.querySelector<HTMLElement>('[data-node="shuffle"]') ?? null
    const k = (kept.current ??= { made: document.createElement('div'), banner: null })
    if (k.banner && k.banner !== banner) k.banner.style.display = ''
    k.banner = banner
    if (!banner) { k.made.remove(); setBox(null); return }
    if (k.made.nextSibling !== banner) banner.before(k.made)
    banner.style.display = 'none'
    setBox(k.made)
  }, [changed])
  useEffect(() => () => {
    const k = kept.current
    if (k?.banner) k.banner.style.display = ''
    k?.made.remove()
    kept.current = null
  }, [])
  return (<>
    <span ref={marker} hidden />
    {box && createPortal(<ShuffleCard play={play} />, box)}
  </>)
}

/** Home with a tile that adds a library at the end of its libraries (where the page has them), drawn and reached as the
    others are. The server's library cards are tiles whose items are "lib<number>". */
export function withAddLibrary(doc: Document): Document {
  const isLibrary = (n: Node) => n.type === 'Card' && n.props?.style === 'tile' && /^lib\d+$/.test(n.props.itemId ?? '')
  let added = false
  const walk = (n: Node): Node => {
    if (added || !n.children?.length) return n
    if (n.children.some(isLibrary)) {
      added = true
      const tile: Node = { id: 'add-library', type: 'Card', props: { style: 'tile', title: t('Add a library'), icon: 'plus' }, action: { type: 'navigate', to: '/settings/libraries?add' } }
      return { ...n, children: [...n.children, tile] } as Node
    }
    const kids = n.children.map(walk)
    return kids.some((k, i) => k !== n.children![i]) ? { ...n, children: kids } as Node : n
  }
  const root = walk(doc.root)
  return added ? { ...doc, root: root as Document['root'] } : doc
}

/** Whether any of these libraries is being read. */
function useScanning(libraries: string[]) {
  const { http } = useSession()
  const [scanning, setScanning] = useState(false)
  const key = libraries.join()
  const look = useCallback(() => {
    void Promise.all(libraries.map((id) => getScan(http, id).then((s) => s.scanning, () => false))).then((all) => setScanning(all.some(Boolean)))
  }, [http, key]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { look() }, [look])
  useChanges(['tasks', 'libraries'], look)
  // Asked again while a scan runs, so that the words go when it ends.
  useEffect(() => {
    if (!scanning) return
    const timer = window.setInterval(look, 5000)
    return () => window.clearInterval(timer)
  }, [scanning, look])
  return scanning
}

/** Titles are on Home already, and more are on the way. */
export function ScanningLine({ libraries }: { libraries: string[] }) {
  const scanning = useScanning(libraries)
  return <p className="screen-scanning" role="status">{scanning ? t('Still reading your files. More will appear.') : ''}</p>
}

/** Libraries, but nothing on Home yet. The words differ while a scan runs. */
export function EmptyHome({ libraries }: { libraries: string[] }) {
  const me = useMe()
  const admin = me?.role === 'admin'
  const scanning = useScanning(libraries)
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
