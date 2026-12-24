// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The column that stays beside every music page: Home, Search and the person's library (playlists, artists, albums).
// ScreenPage draws it beside the page rather than inside it, so it stays as it is while the page changes. It is drawn
// only where the page has room for it; narrower, the music library's own tabs do the job.

import { lazy, Suspense, useEffect, useId, useLayoutEffect, useRef, useState } from 'react'
import { Link, useLocation, useNavigate } from 'react-router-dom'
import { t, tn } from '../../i18n'
import { IconHome, IconSearch } from '../../icons'
import { useTvMode } from '../../tvmode/mode'
import { Button } from '../../ui/Button'
import { Tabs } from '../../ui/Choice'
import { listCollections, listMusicAlbums, listMusicArtists } from '../api/client.generated'
import type { Http } from '../api/http'
import { Cover, coverUrl } from '../music/cover'
import { useSession } from '../session'
import { why } from '../words'
import './music-side.css'

const NewPlaylist = lazy(() => import('../browse/CollectionDialog'))

/** How wide the page has to be for the column, in CSS pixels. */
const ROOM = 1100
const CHUNK = 100

type Tab = 'playlists' | 'artists' | 'albums'
type Row = { id: string; to: string; name: string; second: string; picture?: string; round?: boolean }
type Chunk = { rows: Row[]; next?: string }

// The tab chosen last, for when the column is drawn again. Nobody chose yet: playlists, or albums when there are none.
let lastTab: Tab | undefined

const picture = (id: string) => coverUrl(id + '-cover', { w: 96 })
const matches = (name: string, words: string) => name.toLocaleLowerCase().includes(words.toLocaleLowerCase())

async function chunk(http: Http, tab: Tab, search: string, cursor: string | undefined, signal: AbortSignal): Promise<Chunk> {
  if (tab === 'albums') {
    const page = await listMusicAlbums(http, { limit: CHUNK, cursor, search: search || undefined }, { signal })
    return { next: page.nextCursor, rows: page.items.map((a) => ({ id: a.id, to: '/item/' + encodeURIComponent(a.id), name: a.title, second: a.artist ?? '', picture: a.pictures?.poster ? coverUrl(a.pictures.poster, { w: 96 }) : undefined })) }
  }
  if (tab === 'artists') {
    const page = await listMusicArtists(http, { limit: CHUNK, cursor }, { signal })
    return { next: page.nextCursor, rows: page.items.map((a) => ({ id: a.id, to: '/item/' + encodeURIComponent(a.id), name: a.name, second: tn('{count} song', '{count} songs', a.songs), picture: a.pictures?.poster ? coverUrl(a.pictures.poster, { w: 96 }) : undefined, round: true })) }
  }
  const all = await listCollections(http, { signal })
  return { rows: all.collections.filter((c) => c.kind === 'manual' && !c.system).map((c) => ({ id: c.id, to: '/collections/' + encodeURIComponent(c.id), name: c.name, second: tn('{count} song', '{count} songs', c.count), picture: c.coverId ? picture(c.coverId) : undefined })) }
}

/** Whether a row is the page shown. An album's page is also addressed by its names: /album/<library>?artist=&album=. */
function isHere(r: Row, tab: Tab, here: string, search: string) {
  if (here === r.to) return true
  if (tab !== 'albums' || !here.startsWith('/album/')) return false
  const named = new URLSearchParams(search)
  return named.get('album') === r.name && (named.get('artist') ?? '') === r.second
}

/** One tab's list, a chunk at a time as its end comes into sight. */
function List({ tab, words, here, query, onNone }: { tab: Tab; words: string; here: string; query: string; onNone?: () => void }) {
  const { http } = useSession()
  const go = useNavigate()
  const [making, setMaking] = useState(false)
  // Only albums are searched by the server; the other two are narrowed here.
  const search = tab === 'albums' ? words : ''
  const [got, setGot] = useState<Chunk & { loaded: boolean }>({ rows: [], loaded: false })
  const [failed, setFailed] = useState<unknown>(null)
  const [want, setWant] = useState<{ cursor?: string; n: number }>({ n: 0 })
  const end = useRef<HTMLDivElement | null>(null)
  const noneRef = useRef(onNone)
  noneRef.current = onNone
  const busy = useRef(true)
  useEffect(() => {
    const stop = new AbortController()
    busy.current = true
    setFailed(null)
    chunk(http, tab, search, want.cursor, stop.signal).then(
      (c) => { busy.current = false; if (!want.cursor && !c.rows.length) noneRef.current?.(); setGot((was) => ({ rows: want.cursor ? [...was.rows, ...c.rows] : c.rows, next: c.next, loaded: true })) },
      (e) => { if (!stop.signal.aborted) { busy.current = false; setFailed(e) } },
    )
    return () => stop.abort()
  }, [http, tab, search, want])
  const rows = words && tab !== 'albums' ? got.rows.filter((r) => matches(r.name, words)) : got.rows
  // Watched again after every chunk: a short list (or one narrowed to little) asks for the next one at once.
  useEffect(() => {
    const el = end.current
    if (!el || !got.next || failed) return
    const watch = new IntersectionObserver((seen) => {
      if (busy.current || !seen.some((s) => s.isIntersecting)) return
      busy.current = true
      setWant((w) => ({ cursor: got.next, n: w.n + 1 }))
    }, { root: el.closest('.ms-scroll'), rootMargin: '200px' })
    watch.observe(el)
    return () => watch.disconnect()
  }, [got, failed])
  const none = tab === 'playlists' ? t('No playlists') : tab === 'artists' ? t('No artists') : t('No albums')
  return (
    <>
      <ul className="ms-list">
        {rows.map((r) => (
          <li key={r.id}>
            <Link to={r.to} className="ms-row" aria-current={isHere(r, tab, here, query) ? 'page' : undefined}>
              <Cover className={r.round ? 'ms-art round' : 'ms-art'} src={r.picture} title={r.name} lazy />
              <span className="ms-words"><bdi className="ms-name">{r.name}</bdi>{r.second && <span className="ms-second"><bdi>{r.second}</bdi></span>}</span>
            </Link>
          </li>
        ))}
      </ul>
      {failed ? <div className="ms-note" role="alert"><p>{why(failed)}</p><Button size="sm" onClick={() => setWant((w) => ({ cursor: w.cursor, n: w.n + 1 }))}>{t('Try again')}</Button></div>
        : !got.loaded || got.next ? <p className="ms-note" role="status">{t('Loading…')}</p>
        : !rows.length && <div className="ms-note"><p role="status">{words ? t('Nothing matches') : none}</p>
          {tab === 'playlists' && !words && <Button size="sm" onClick={() => setMaking(true)}>{t('New playlist')}</Button>}</div>}
      {making && <Suspense fallback={null}><NewPlaylist title={t('New playlist')} onClose={() => setMaking(false)} onSaved={(c) => { setMaking(false); setWant((w) => ({ n: w.n + 1 })); go('/collections/' + encodeURIComponent(c.id)) }} /></Suspense>}
      <div ref={end} className="ms-end" aria-hidden="true" />
    </>
  )
}

function Column({ library }: { library: string }) {
  const { pathname, search: query } = useLocation()
  const here = pathname.replace(/(.)\/+$/, '$1')
  const [tab, setTab] = useState<Tab>(lastTab ?? 'playlists')
  const [typed, setTyped] = useState('')
  const [words, setWords] = useState('')
  const panel = useId()
  useEffect(() => {
    const timer = window.setTimeout(() => setWords(typed.trim()), 250)
    return () => window.clearTimeout(timer)
  }, [typed])
  const home = '/library/' + encodeURIComponent(library)
  return (
    <aside className="ms-side">
      <nav className="ms-panel" aria-label={t('Music')}>
        <ul className="ms-places">
          <li><Link to={home} className="ms-place" aria-current={here === home ? 'page' : undefined}><IconHome />{t('Home')}</Link></li>
          <li><Link to="/search" className="ms-place"><IconSearch />{t('Search')}</Link></li>
        </ul>
        <h2 className="ms-head">{t('Your library')}</h2>
        <Tabs look="seg" className="ms-tabs" label={t('Your library')} panelId={panel} value={tab} onChange={(v) => { lastTab = v; setTab(v) }}
          items={[{ value: 'playlists', label: t('Playlists') }, { value: 'artists', label: t('Artists') }, { value: 'albums', label: t('Albums') }]} />
        <input type="search" className="ms-search" value={typed} onChange={(e) => setTyped(e.target.value)} placeholder={t('Search your library')} aria-label={t('Search your library')} />
        <div className="ms-scroll" id={panel} role="tabpanel" aria-label={tab === 'playlists' ? t('Playlists') : tab === 'artists' ? t('Artists') : t('Albums')}>
          <List key={tab + (tab === 'albums' ? '\n' + words : '')} tab={tab} words={words} here={here} query={query} onNone={tab === 'playlists' && !lastTab ? () => setTab('albums') : undefined} />
        </div>
      </nav>
    </aside>
  )
}

/** The column, where the page is wide enough. `library` is the music library Home leads to. */
export function MusicSide({ library }: { library: string }) {
  const tv = useTvMode()
  const mark = useRef<HTMLSpanElement | null>(null)
  const [wide, setWide] = useState(false)
  // The page's own width decides, not the window's: a look with a menu at the side leaves less of it.
  useLayoutEffect(() => {
    const page = mark.current?.parentElement
    if (!page) return
    const read = () => setWide(page.clientWidth >= ROOM)
    read()
    const watch = new ResizeObserver(read)
    watch.observe(page, { box: 'border-box' })
    return () => watch.disconnect()
  }, [tv])
  if (tv) return null
  return <><span ref={mark} hidden />{wide && <Column library={library} />}</>
}
