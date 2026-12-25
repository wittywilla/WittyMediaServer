// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What a list of songs on a server's page can ask of the app (sdui/host.tsx, useSongs): the hearts, a station from a
// song, a shuffle of what is listed and playing on another device.
import { AHEAD_PATH, prepareAhead, useMayPrepare } from '../music/ahead'
import { onQueue } from '../music/queueVersion'
import { playQueued } from '../music/request'
import { createElement, lazy, Suspense, useCallback, useEffect, useState } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import { t } from '../../i18n'
import { bump } from '../../sdui/client'
import type { SongTools } from '../../sdui/host'
import { toast } from '../../ui/Toast'
import { addToQueue, getItem, getSongRadio, listLikedSongs, queueCollection, setReaction, startQueue } from '../api/client.generated'
import { maySave } from '../edit/rules'
import { mediaKind } from '../remote/rules'
import { useRemote } from '../remote/RemoteProvider'
import { useSession } from '../session'
import { why } from '../words'

const AddToPlaylist = lazy(() => Promise.all([import('../music/Playlist'), import('../music/music.css')]).then(([m]) => ({ default: m.AddToPlaylist })))

const LyricTiming = lazy(() => import('../edit/TitleFile').then((m) => ({ default: m.SongEditor })))

const MusicEdit = lazy(() => import('../edit/MusicEdit').then((m) => ({ default: m.MusicEdit })))

export function useSongs({ music, library }: { music: boolean; library: string }): SongTools {
  const { http, me } = useSession()
  const [adding, setAdding] = useState<string | null>(null)
  const [timing, setTiming] = useState<{ id: string; title: string } | null>(null)
  const [editing, setEditing] = useState<string | null>(null)
  const remote = useRemote()
  const nav = useNavigate()
  const collection = /^\/collections\/([^/]+)/.exec(useLocation().pathname)?.[1]
  const [liked, setLiked] = useState<ReadonlySet<string> | null>(null)
  useEffect(() => {
    let on = true
    setLiked(null)
    if (music) listLikedSongs(http, library ? { library } : undefined).then((l) => { if (on) setLiked(new Set(l.ids)) }, () => { /* no hearts until they can be read */ })
    return () => { on = false }
  }, [http, music, library])
  const failed = useCallback((e: unknown) => { toast(why(e), { tone: 'danger' }) }, [])
  const like = useCallback((ids: string[], want: boolean) => {
    // Shown at once; a song the server refused goes back.
    const show = (list: string[], on: boolean) => setLiked((was) => { if (!was) return was; const next = new Set(was); for (const id of list) { if (on) next.add(id); else next.delete(id) } return next })
    const changed = ids.filter((id) => liked?.has(id) !== want)
    show(changed, want)
    void (async () => {
      for (let i = 0; i < changed.length; i++) {
        try { await setReaction(http, changed[i], { value: want ? 1 : 0 }) } catch (e) { show(changed.slice(i), !want); failed(e); return }
      }
    })()
  }, [http, liked, failed])
  const play = useCallback((items: string[], shuffle: boolean) => { void onQueue(http, (q) => startQueue(http, { items, shuffle }, q)).then(() => playQueued(nav), failed) }, [http, nav, failed])
  // A collection is shuffled whole by the server: the page may show only the first of it.
  const shuffle = useCallback((ids: string[]) => {
    if (!collection) return play(ids, true)
    void onQueue(http, (q) => queueCollection(http, { collectionId: decodeURIComponent(collection), how: 'replace', shuffle: true }, q)).then(() => playQueued(nav), failed)
  }, [http, collection, play, nav, failed])
  const station = useCallback((id: string) => {
    void getSongRadio(http, id).then((r) => {
      if (r.items.length) play([id, ...r.items.map((s) => s.id).filter((x) => x !== id)], false)
      else toast(t('Nothing else here sounds like it yet.'), { tone: 'warn' })
    }, failed)
  }, [http, play, failed])
  const playOn = useCallback((id: string, title: string) => { void getItem(http, id).then((i) => remote.open({ item: i.id, title: i.title || title, kind: mediaKind(i.kind) }), failed) }, [http, remote, failed])
  const playNext = useCallback((id: string) => { void onQueue(http, (q) => addToQueue(http, { items: [id], at: 'next' }, q)).then(() => toast(t('Plays next'), { tone: 'ok' }), failed) }, [http, failed])
  const mayPrepare = useMayPrepare(http, music)
  const prepare = useCallback((id: string) => { void prepareAhead(http, [id], () => nav(AHEAD_PATH)) }, [http, nav])
  const lyrics = useCallback((id: string, title: string) => setTiming({ id, title }), [])
  const open = adding ? createElement(AddToPlaylist, { http, items: [adding], close: () => setAdding(null) })
    : timing ? createElement(LyricTiming, { http, songId: timing.id, title: timing.title, close: () => setTiming(null), saved: bump })
      : editing ? createElement(MusicEdit, { kind: 'song', ids: [editing], close: () => setEditing(null), onChanged: bump }) : null
  const dialog = open && createElement(Suspense, { fallback: null }, open)
  return { liked: music ? liked : null, like, shuffle, station, playNext, dialog, ...(remote.allowed ? { playOn } : {}), ...(mayPrepare ? { prepare } : {}), ...(maySave(me) ? { addTo: setAdding } : {}), ...(me?.role === 'admin' ? { lyrics, edit: setEditing } : {}) }
}
