// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What creators' pages share: a paged grid of videos, creator tiles and the Subscribe switch.

import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react'
import { Link } from 'react-router-dom'
import { date, num, t, tn } from '../../i18n'
import { Button } from '../../ui/Button'
import { EmptyState } from '../../ui/EmptyState'
import { toast } from '../../ui/Toast'
import { getCreator, getCreatorArtPath, getPicturePath, listVideos, subscribeToCreator, type Creator, type ListVideosQuery, type Video } from '../api/client.generated'
import { BASE } from '../api/http'
import { clock } from '../player/media'
import { useMe, useSession } from '../session'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { creatorPath, videoPath } from './model'
import './browse.css'

export function useVideos(query: ListVideosQuery) {
  const { http } = useSession()
  const [videos, setVideos] = useState<Video[] | null>(null)
  const [more, setMore] = useState(false)
  const [failed, setFailed] = useState<unknown>(null)
  const [n, setN] = useState(0)
  const key = JSON.stringify(query)
  const run = useRef(0)
  const busy = useRef(false)
  const load = useCallback((offset: number) => {
    const mine = run.current
    if (offset && busy.current) return
    busy.current = true
    listVideos(http, { ...query, offset }).then((p) => {
      if (mine !== run.current) return
      setVideos((was) => (offset && was ? [...was, ...p.videos.filter((v) => !was.some((w) => w.item.id === v.item.id))] : p.videos))
      setMore(p.more)
      setFailed(null)
    }, (e) => { if (mine === run.current) setFailed(e) }).finally(() => { if (mine === run.current) busy.current = false })
  }, [http, key]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    run.current++
    busy.current = false
    setVideos(null); setFailed(null); setMore(false)
    load(0)
  }, [load, n])
  return { videos, more, failed, loadMore: () => load(videos?.length ?? 0), retry: () => setN((x) => x + 1), change: setVideos }
}

/** The day a video was put up, as this person writes dates. The server sends a plain day, which belongs to no time zone. */
export const uploaded = (day: string) => date(new Date(day.slice(0, 10) + 'T12:00:00'))

export function VideoCard({ v, to }: { v: Video; to?: string }) {
  const picture = v.item.pictures?.thumbnail ?? v.item.pictures?.backdrop ?? v.item.pictures?.poster
  // A video nobody has opened yet says nothing of views: a wall of "0 views" is noise.
  const facts = [v.views > 0 && tn('{count} view', '{count} views', v.views), v.uploadDate && uploaded(v.uploadDate)].filter(Boolean).join(' · ')
  return (
    <li>
      <Link className="br-video" to={to ?? videoPath(v.item.id)}>
        <span className={'br-shot' + (v.vertical ? ' tall' : '')}>
          {picture && <img src={BASE + getPicturePath(picture, { w: 480 })} alt="" loading="lazy" />}
          {!!v.item.runtimeMs && <span className="br-time">{clock(v.item.runtimeMs / 1000)}</span>}
        </span>
        <b><bdi>{v.item.title}</bdi></b>
        <span className="muted br-line"><bdi>{v.creator}</bdi></span>
        {facts && <span className="muted br-line">{facts}</span>}
      </Link>
    </li>
  )
}

export function VideoGrid({ list, empty, to }: { list: ReturnType<typeof useVideos>; empty: ReactNode; to?: (v: Video) => string }) {
  if (list.failed && !list.videos) return <LoadFailed what={t('These videos')} why={why(list.failed)} retry={list.retry} />
  if (!list.videos) return <Spinner />
  if (!list.videos.length) return <>{empty}</>
  return (<>
    <ul className="br-videos">{list.videos.map((v) => <VideoCard key={v.item.id} v={v} to={to?.(v)} />)}</ul>
    {!!list.failed && <div className="error" role="alert">{why(list.failed)}</div>}
    {list.more && <div className="br-tools"><Button onClick={list.loadMore}>{t('Show more')}</Button></div>}
  </>)
}

export const nothing = (text: string) => <EmptyState title={t('Nothing here yet')} text={text} />

export function Avatar({ id, has, name }: { id: string; has: boolean; name: string }) {
  return has
    ? <img className="br-avatar" src={BASE + getCreatorArtPath(id, 'avatar')} alt="" loading="lazy" />
    : <span className="br-avatar" aria-hidden="true">{name.slice(0, 1).toUpperCase()}</span>
}

export function CreatorTiles({ creators }: { creators: Creator[] }) {
  return (
    <ul className="br-people">
      {creators.map((c) => (
        <li key={c.id}>
          <Link to={creatorPath(c.id)}>
            <Avatar id={c.id} has={c.hasAvatar} name={c.name} />
            <b><bdi>{c.name}</bdi></b>
            <span className="muted">{tn('{count} video', '{count} videos', c.videos)}{c.subscribed ? ' · ' + t('Subscribed') : ''}</span>
          </Link>
        </li>
      ))}
    </ul>
  )
}

/** A guest follows nobody, and nothing shows until the account is known. */
export function Subscribe({ id, subscribed, count }: { id: string; subscribed: boolean; count?: number }) {
  const { http } = useSession()
  const me = useMe()
  const [on, setOn] = useState(subscribed)
  const [busy, setBusy] = useState(false)
  useEffect(() => setOn(subscribed), [subscribed, id])
  if (!me || me.role === 'guest') return null
  const flip = async () => {
    setBusy(true)
    try { setOn((await subscribeToCreator(http, id, { on: !on })).subscribed) } catch (e) { toast(why(e), { tone: 'danger' }) }
    setBusy(false)
  }
  return <Button size="sm" variant={on ? 'default' : 'primary'} aria-pressed={on} busy={busy} onClick={() => void flip()}>{on ? t('Subscribed') : t('Subscribe')}{count ? <span className="muted"> {num(count)}</span> : null}</Button>
}

// Whether you follow this creator is the creator's to say, not the video's.
export function Subscribed({ id }: { id: string }) {
  const { http } = useSession()
  const [on, setOn] = useState<boolean | null>(null)
  useEffect(() => {
    let live = true
    getCreator(http, id).then((p) => { if (live) setOn(p.creator.subscribed) }, () => {})
    return () => { live = false }
  }, [http, id])
  return on === null ? null : <Subscribe id={id} subscribed={on} />
}
