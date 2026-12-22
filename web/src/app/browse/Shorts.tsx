// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// An upright-videos library: one video at a time, swiped, scrolled or stepped with keys, with For You, Following,
// Liked and Creators.

import { useCallback, useEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from 'react'
import { Link, useSearchParams } from 'react-router-dom'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Tabs } from '../../ui/Choice'
import { EmptyState } from '../../ui/EmptyState'
import { Sheet } from '../../ui/Overlay'
import { getCreator, getVideo, listForYou, listVideos, type Library, type Video } from '../api/client.generated'
import { useSession } from '../session'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { nothing, Subscribe, useVideos, VideoGrid } from './cards'
import { Clip } from './Clip'
import { Comments } from './Comments'
import { People } from './Creators'
import { creatorPath, videoPath } from './model'
import { Reactions } from './Reactions'
import './browse.css'

export function ShortsLibrary({ library }: { library: Library }) {
  const [params, setParams] = useSearchParams()
  const tab = params.get('tab') ?? 'foryou'
  const [seed, setSeed] = useState(() => Math.floor(Math.random() * 1e9))
  return (
    <div className="br-page">
      <h1 className="sr-only">{library.name}</h1>
      <div className="br-tools">
        <Tabs label={library.name} look="seg" value={tab} onChange={(v) => setParams(v === 'foryou' ? {} : { tab: v })}
          items={[{ value: 'foryou', label: t('For You') }, { value: 'following', label: t('Following') }, { value: 'liked', label: t('Liked') }, { value: 'creators', label: t('Creators') }]} />
        {tab === 'foryou' && <Button size="sm" onClick={() => { setParams({}); setSeed(Math.floor(Math.random() * 1e9)) }}>{t('Reshuffle')}</Button>}
      </div>
      {tab === 'foryou' && <Feed key={'f' + seed} library={library.id} seed={seed} />}
      {tab === 'following' && <Feed key="following" library={library.id} />}
      {tab === 'liked' && <Liked library={library.id} />}
      {tab === 'creators' && <People library={library.id} />}
    </div>
  )
}

function Liked({ library }: { library: string }) {
  const list = useVideos({ library, liked: true })
  return <VideoGrid list={list} to={(v) => '?v=' + encodeURIComponent(v.item.id)} empty={nothing(t('Videos you like appear here.'))} />
}

// With a seed, For You; without, what the creators you follow made.
function Feed({ library, seed }: { library: string; seed?: number }) {
  const { http } = useSession()
  const [params, setParams] = useSearchParams()
  const start = useRef(params.get('v'))
  const [ids, setIds] = useState<string[] | null>(null)
  const [at, setAt] = useState(0)
  const [more, setMore] = useState(false)
  const [failed, setFailed] = useState<unknown>(null)
  const [video, setVideo] = useState<Video | null>(null)
  const [muted, setMuted] = useState(false)
  const [comments, setComments] = useState(false)
  const offset = useRef(0)
  const busy = useRef(false)
  const player = useRef<HTMLVideoElement | null>(null)
  const stage = useRef<HTMLDivElement | null>(null)
  const down = useRef<number | null>(null)
  const wheeled = useRef(0)

  const load = useCallback(async () => {
    if (busy.current) return
    busy.current = true
    try {
      let found: string[]
      if (seed === undefined) {
        const p = await listVideos(http, { library, subscribed: true, limit: 12, offset: offset.current })
        found = p.videos.map((v) => v.item.id); setMore(p.more)
      } else {
        const p = await listForYou(http, library, { seed, limit: 12, offset: offset.current })
        found = p.cards.map((c) => c.item.id); setMore(p.more)
      }
      offset.current += found.length
      // A video a link named plays first, then the feed follows.
      const first = start.current ? [start.current] : []
      setIds((was) => [...new Set([...(was ?? first), ...found])])
      setFailed(null)
    } catch (e) { setFailed(e) }
    busy.current = false
  }, [http, library, seed])
  useEffect(() => { void load() }, [load])
  useEffect(() => { if (ids && more && at >= ids.length - 4) void load() }, [at, ids, more, load])

  const id = ids?.[at]
  useEffect(() => {
    if (!id) return
    let on = true
    setVideo(null); setComments(false)
    getVideo(http, id).then((v) => { if (on) setVideo(v) }, () => {
      // One that is gone or isn't this person's is taken out of the feed.
      if (on) setIds((was) => was?.filter((x) => x !== id) ?? null)
    })
    setParams((q) => { const next = new URLSearchParams(q); next.set('v', id); return next }, { replace: true })
    return () => { on = false }
  }, [http, id]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { if (ids?.length) stage.current?.focus({ preventScroll: true }) }, [!!ids?.length]) // eslint-disable-line react-hooks/exhaustive-deps

  const step = (d: number) => setAt((x) => Math.max(0, Math.min((ids?.length ?? 1) - 1, x + d)))
  const pause = () => { const v = player.current; if (v) { if (v.paused) void v.play().catch(() => {}); else v.pause() } }
  const keys = (e: KeyboardEvent) => {
    if (e.altKey || e.ctrlKey || e.metaKey) return
    const onButton = (e.target as HTMLElement).closest('button, a')
    if (e.key === 'ArrowDown' || e.key === 'PageDown' || e.key === 'j') step(1)
    else if (e.key === 'ArrowUp' || e.key === 'PageUp' || e.key === 'k') step(-1)
    else if (e.key === 'm') setMuted((x) => !x)
    else if (e.key === ' ' && !onButton) pause()
    else return
    e.preventDefault(); e.stopPropagation()
  }
  const up = (e: PointerEvent) => {
    if (down.current === null) return
    const moved = down.current - e.clientY
    down.current = null
    if (Math.abs(moved) > 50) step(moved > 0 ? 1 : -1)
    else if (e.target === player.current) pause()
  }

  if (failed && !ids) return <LoadFailed what={t('These videos')} why={why(failed)} retry={() => void load()} />
  if (!ids) return <Spinner />
  if (!ids.length) return seed === undefined
    ? <EmptyState title={t('Nothing here yet')} text={t('Follow a creator, and their videos show here.')} />
    : <EmptyState title={t('No videos yet')} text={t('Put video files in this library’s folders and scan it.')} />
  return (
    <div className="br-feed" onKeyDown={keys}>
      <div ref={stage} className="br-short" tabIndex={0} role="group" aria-label={t('Videos. Up and down arrows change the video, space pauses, M mutes.')}
        onPointerDown={(e) => { down.current = e.clientY }} onPointerUp={up} onPointerCancel={() => { down.current = null }}
        onWheel={(e) => { if (Math.abs(e.deltaY) > 20 && Date.now() - wheeled.current > 600) { wheeled.current = Date.now(); step(e.deltaY > 0 ? 1 : -1) } }}>
        {id && <Clip key={id} id={id} restart loop muted={muted} label={video?.item.title ?? t('Video')} ref={(v) => { player.current = v }} />}
      </div>
      <div className="br-rail">
        {video && <>
          <b><bdi>{video.item.title}</bdi></b>
          <Link to={creatorPath(video.creatorId)}><bdi>{video.creator}</bdi></Link>
          <Subscribed key={video.creatorId} id={video.creatorId} />
          <Reactions video={video} />
          <Button size="sm" onClick={() => setComments(true)}>{t('Comments')} {video.comments || ''}</Button>
          <Link to={videoPath(video.item.id)}>{t('Details')}</Link>
        </>}
        <Button size="sm" aria-pressed={muted} onClick={() => setMuted((x) => !x)}>{t('Mute')}</Button>
        <Button size="sm" disabled={at === 0} onClick={() => step(-1)}>{t('Previous video')}</Button>
        <Button size="sm" disabled={at >= ids.length - 1} onClick={() => step(1)}>{t('Next video')}</Button>
        <p role="status" className="muted">{at >= ids.length - 1 && !more ? t('You’ve reached the end.') : ''}</p>
      </div>
      {comments && id && <Sheet title={t('Comments')} onClose={() => setComments(false)}><Comments id={id} /></Sheet>}
    </div>
  )
}

// Whether you follow this creator is the creator's to say, not the video's.
function Subscribed({ id }: { id: string }) {
  const { http } = useSession()
  const [on, setOn] = useState<boolean | null>(null)
  useEffect(() => {
    let live = true
    getCreator(http, id).then((p) => { if (live) setOn(p.creator.subscribed) }, () => {})
    return () => { live = false }
  }, [http, id])
  return on === null ? null : <Subscribe id={id} subscribed={on} />
}
