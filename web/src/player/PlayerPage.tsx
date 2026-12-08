// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { lazy, Suspense, useEffect, useMemo, useState } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import { api, getPrefs, isBluray, isDisc, type Item, type Prefs } from '../api'
import { IconClose } from '../icons'
import { PlayerChromeContext, usePlayerChrome, type PlayerChrome } from './chrome'
import { queued } from '../remote/videoQueue'
import { ModulePlayer } from '../moduleRegistry'
import { t } from '../i18n'
import { setDockTv, useDockTv } from './dock'

const VideoPlayer = lazy(() => import('./VideoPlayer'))
const TvMini = lazy(() => import('../pages/tv/TvMini'))
const loading = <div className="player"><div className="center-spinner"><div className="spinner" /></div></div>

type Playing = { id: string; search: string }

// PlayerDock hosts the one player of the app. On /play/:id it fills the
// screen; navigating elsewhere with "back" keeps the same player (and its
// stream and disc session) running as a mini player in the corner. It is
// rendered at a fixed spot in the app tree so React never remounts it when
// the page around it changes.
//
// A WittyTV channel goes in the same corner (player/dock.ts, pages/tv/TvMini): its watch view
// (/tv/watch/:key) is the TV section's own, and leaving it for anywhere but the guide keeps the
// channel playing here. One thing plays at a time: a film or episode ends a channel in the dock,
// and a channel ends a film's.
export function PlayerDock() {
  const loc = useLocation()
  const nav = useNavigate()
  const match = loc.pathname.match(/^\/play\/([^/]+)/)
  const tvMatch = loc.pathname.match(/^\/tv\/watch\/([^/]+)/)
  const [session, setSession] = useState<Playing | null>(null)
  const tv = useDockTv()
  const fromUrl = match ? { id: match[1], search: loc.search } : null
  useEffect(() => {
    if (fromUrl) { setDockTv(null); setSession((s) => (s && s.id === fromUrl.id && s.search === fromUrl.search ? s : fromUrl)) }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [fromUrl?.id, fromUrl?.search])
  const tvKey = tvMatch ? decodeURIComponent(tvMatch[1]) : null
  useEffect(() => {
    if (tvKey) { setSession(null); setDockTv({ key: tvKey, search: loc.search }) }
  }, [tvKey, loc.search])
  const cur = fromUrl || session
  const full = !!fromUrl
  const chrome = useMemo<PlayerChrome | null>(() => {
    if (!cur) return null
    const leave = () => {
      // Back to where the viewer came from when that is inside the app.
      if ((window.history.state?.idx ?? 0) > 0) nav(-1)
      else nav(`/item/${cur.id}`, { replace: true })
    }
    return {
      mini: !full,
      minimize: () => { if (full) leave() },
      expand: () => { if (!full) nav(`/play/${cur.id}${cur.search}`) },
      close: () => { setSession(null); if (full) leave() },
    }
  }, [cur?.id, cur?.search, full, nav]) // eslint-disable-line react-hooks/exhaustive-deps
  if (tv && !tvKey && !cur) return <Suspense fallback={null}><TvMini tv={tv} /></Suspense>
  if (!cur || !chrome) return null
  return (
    <PlayerChromeContext.Provider value={chrome}>
      <PlayerPage key={cur.id + cur.search} id={cur.id} search={cur.search} />
    </PlayerChromeContext.Provider>
  )
}

function PlayerPage({ id, search }: { id: string; search: string }) {
  const params = useMemo(() => new URLSearchParams(search), [search])
  const [item, setItem] = useState<Item | null>(null)
  const [err, setErr] = useState('')
  const [prefs, setPrefs] = useState<Prefs | null>(null)
  // Playing a list through: the server says what comes next in it. A queue sent from another
  // device says so itself (remote/videoQueue.ts).
  const listId = params.get('collection')
  useEffect(() => { api.get<Item>(`/items/${id}${listId ? `?collection=${encodeURIComponent(listId)}` : ''}`).then((it) => setItem(queued(it))).catch((e) => setErr(e.message)) }, [id, listId])
  useEffect(() => { getPrefs().then(setPrefs) }, [])
  if (err) return <div className="player"><div className="overlay-msg"><div className="box">{err}<br /><BackButton /></div></div></div>
  if (!item || !prefs) return loading
  const startParam = params.get('start')
  const startAt = startParam != null ? Number(startParam) : null
  if (isDisc(item)) {
    // The disc player is WittyDisc's (players: disc), which WittyDVD and WittyBluray bring.
    return <ModulePlayer mediaKind="disc" modules={[isBluray(item) ? 'wittybluray' : 'wittydvd']} item={item} params={Object.fromEntries(params)} startAt={startAt} fallback={loading} />
  }
  return <Suspense fallback={loading}><VideoPlayer item={item} startAt={startAt} /></Suspense>
}

function BackButton() {
  const { close } = usePlayerChrome()
  return <button className="btn" style={{ marginTop: 10 }} onClick={close}><IconClose /> {t('Close')}</button>
}
