// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// One creator's video: the picture, who made it, what people said and what comes next.

import { lazy, Suspense, useEffect, useState, type FormEvent } from 'react'
import { Link, useNavigate } from 'react-router-dom'
import { t, tn } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input, Select, Textarea } from '../../ui/Field'
import { Dialog } from '../../ui/Overlay'
import { editVideo, getVideo, listRelatedVideos, type Playback, type Video } from '../api/client.generated'
import { useMe, useSession } from '../session'
import { LoadFailed, Spinner } from '../ui/parts'
import { useTvMode } from '../../tvmode/mode'
import { useTitle } from '../ui/a11y'
import { why } from '../words'
import { trackName } from '../player/media'
import { deviceChoice, setDeviceChoice, type Where } from '../player/quality'
import { ladderOptions, streamingSoon, trackWords } from '../player/streaming'
import { Avatar, Subscribed, uploaded, VideoCard } from './cards'
import { Clip } from './Clip'
import { Comments } from './Comments'
import { creatorPath, listed, mayCreate, sourceOf } from './model'
import { Reactions } from './Reactions'
import './browse.css'

const ShareDialog = lazy(() => import('../edit/ShareDialog').then((m) => ({ default: m.ShareDialog })))
const SubtitlesDialog = lazy(() => import('../edit/Subtitles').then((m) => ({ default: m.SubtitlesDialog })))
const EditDetails = lazy(() => import('../edit/EditDetails').then((m) => ({ default: m.EditDetails })))

export function Watch({ id }: { id: string }) {
  const { http } = useSession()
  const me = useMe()
  const go = useNavigate()
  const tv = useTvMode()
  const [video, setVideo] = useState<Video | null>(null)
  const [next, setNext] = useState<Video[]>([])
  const [failed, setFailed] = useState<unknown>(null)
  const [n, setN] = useState(0)
  const [wide, setWide] = useState(false)
  const [open, setOpen] = useState(false)
  const [dialog, setDialog] = useState<'share' | 'edit' | 'video' | 'subtitles' | null>(null)
  const [playback, setPlayback] = useState<Playback | null>(null)
  const [subtitle, setSubtitle] = useState<number | null | undefined>(undefined)
  const [quality, setQuality] = useState<{ where: Where; chosen: string } | null>(null)
  // Counts the choices made here: only a choice starts the stream again.
  const [asks, setAsks] = useState(0)
  useEffect(() => { setVideo(null); setNext([]); setOpen(false); setPlayback(null); setSubtitle(undefined) }, [id])
  useEffect(() => {
    let on = true
    void streamingSoon(http).then((mine) => { if (on && mine) { const where: Where = mine.away ? 'away' : 'home'; setQuality({ where, chosen: deviceChoice(where) }) } })
    return () => { on = false }
  }, [http])
  useEffect(() => {
    let on = true
    setFailed(null)
    getVideo(http, id).then((v) => { if (on) setVideo(v) }, (e) => { if (on) setFailed(e) })
    listRelatedVideos(http, id).then((p) => { if (on) setNext(p.videos) }, () => {})
    return () => { on = false }
  }, [http, id, n])
  useTitle(video?.item.title ?? t('Loading'))
  if (failed && !video) return <LoadFailed what={t('This video')} why={why(failed)} retry={() => setN((x) => x + 1)} />
  if (!video) return <Spinner />
  const source = sourceOf(video)
  const overview = video.item.overview ?? ''
  const views = video.views + video.origViews
  const sizes = quality ? ladderOptions(t('Follow my account'), playback?.ladder, quality.chosen) : []
  return (
    <div className={'br-watch' + (wide ? ' theatre' : '')}>
      <div className="br-stage">
        <Clip key={id} id={id} label={video.item.title} controls={!tv} subtitle={subtitle} quality={asks} onPlayback={setPlayback} onEnded={() => { if (next[0]) go('/video/' + encodeURIComponent(next[0].item.id)) }} />
        {/* A remote can't work a video's own controls: here the picture is one stop, which opens the full player. */}
        {tv && <Link className="br-screen" data-tv-first to={'/play/' + encodeURIComponent(id)} aria-label={t('Full screen')} />}
        <div className="br-tune">
          {!!playback?.subtitleTracks.length && (
            <Field label={t('Subtitles')}><Select value={String(subtitle === undefined ? playback.subtitleTrack ?? playback.subtitleTracks.find((s) => s.default && s.url)?.index ?? '' : subtitle ?? '')}
              onChange={(e) => setSubtitle(e.target.value === '' ? null : Number(e.target.value))}
              options={[{ value: '', label: t('Off') }, ...playback.subtitleTracks.map((s, n) => ({ value: String(s.index), label: trackName(s, n, trackWords()) }))]} /></Field>
          )}
          {quality && <Field label={t('Quality')}><Select value={sizes.find((o) => o.on)?.value ?? 'auto'} options={sizes}
            onChange={(e) => { setDeviceChoice(quality.where, e.target.value); setQuality({ ...quality, chosen: e.target.value }); setAsks((x) => x + 1) }} /></Field>}
        </div>
      </div>
      <div className="br-about">
        <h1><bdi>{video.item.title}</bdi></h1>
        <div className="br-doing">
          <span className="br-by"><Link className="br-by" to={creatorPath(video.creatorId)}><Avatar id={video.creatorId} has={video.hasAvatar} name={video.creator} /> <b><bdi>{video.creator}</bdi></b></Link><Subscribed key={video.creatorId} id={video.creatorId} /></span>
          <Reactions video={video} />
          {mayCreate(me) && <Button size="sm" onClick={() => setDialog('share')}>{t('Share')}</Button>}
          {!tv && <Button size="sm" className="br-wide" aria-pressed={wide} onClick={() => setWide((x) => !x)}>{t('Theatre mode')}</Button>}
          {me?.role === 'admin' && <>
            <Button size="sm" onClick={() => setDialog('edit')}>{t('Edit details')}</Button>
            <Button size="sm" onClick={() => setDialog('subtitles')}>{t('Subtitles')}</Button>
            <Button size="sm" onClick={() => setDialog('video')}>{t('Source and tags')}</Button>
          </>}
        </div>
        <div className="br-desc">
        <p className="br-facts">{[views > 0 && tn('{count} view', '{count} views', views), video.uploadDate && uploaded(video.uploadDate), video.platform].filter(Boolean).join(' · ')}</p>
        {overview && <p className={open ? 'br-text' : 'br-text br-clamp'} dir="auto">{overview}</p>}
        {overview.length > 200 && <Button size="sm" variant="ghost" aria-expanded={open} onClick={() => setOpen((x) => !x)}>{open ? t('Show less') : t('Show more')}</Button>}
        {source && <p><a href={source} target="_blank" rel="noopener noreferrer">{t('Source')}</a>{video.origViews > 0 && <span className="muted"> · {tn('{count} view there', '{count} views there', video.origViews)}</span>}</p>}
        {!!video.custom?.length && <dl className="br-custom">{video.custom.map((c) => <div key={c.name}><dt>{c.name}</dt><dd>{c.value}</dd></div>)}</dl>}
        </div>
        <Comments id={id} />
      </div>
      <aside className="br-next" data-nav-column aria-label={t('Up next')}>
        <h2>{t('Up next')}</h2>
        <ul className="br-videos">{next.map((v) => <VideoCard key={v.item.id} v={v} />)}</ul>
      </aside>
      <Suspense fallback={null}>
        {dialog === 'subtitles' && <SubtitlesDialog itemId={id} close={() => setDialog(null)} />}
        {dialog === 'share' && <ShareDialog itemId={id} close={() => setDialog(null)} />}
        {dialog === 'edit' && <EditDetails itemId={id} close={() => setDialog(null)} onChanged={() => setN((x) => x + 1)} />}
      </Suspense>
      {dialog === 'video' && <VideoDetails video={video} onClose={() => setDialog(null)} onSaved={(v) => { setVideo(v); setDialog(null) }} />}
    </div>
  )
}

function VideoDetails({ video, onClose, onSaved }: { video: Video; onClose: () => void; onSaved: (v: Video) => void }) {
  const { http } = useSession()
  const [f, setF] = useState({ creator: video.creator, platform: video.platform ?? '', sourceUrl: video.sourceUrl ?? '', uploadDate: video.uploadDate ?? '', playlist: video.playlist ?? '' })
  // The video doesn't carry its tags here, so they are only sent when someone types new ones.
  const [tags, setTags] = useState('')
  const [custom, setCustom] = useState((video.custom ?? []).map((c) => c.name + ': ' + c.value).join('\n'))
  const [failure, setFailure] = useState('')
  const [busy, setBusy] = useState(false)
  const save = async (e: FormEvent) => {
    e.preventDefault()
    setBusy(true); setFailure('')
    const fields = custom.split('\n').flatMap((line) => { const i = line.indexOf(':'); return i > 0 ? [{ name: line.slice(0, i).trim(), value: line.slice(i + 1).trim() }] : [] })
    try { onSaved(await editVideo(http, video.item.id, { ...f, ...(tags.trim() ? { tags: listed(tags) } : {}), custom: fields })) } catch (x) { setFailure(why(x)); setBusy(false) }
  }
  const field = (k: keyof typeof f, label: string) => <Field label={label}><Input value={f[k]} onChange={(e) => setF((was) => ({ ...was, [k]: e.target.value }))} required={k === 'creator'} /></Field>
  return (
    <Dialog title={t('Source and tags')} onClose={onClose}
      actions={<><Button variant="ghost" onClick={onClose}>{t('Cancel')}</Button><Button variant="primary" type="submit" form="br-video" busy={busy}>{t('Save')}</Button></>}>
      <form id="br-video" className="ui-dialog-form" onSubmit={(e) => void save(e)}>
        {field('creator', t('Creator'))}
        {field('platform', t('Where it came from'))}
        {field('sourceUrl', t('Source address'))}
        {field('uploadDate', t('Date'))}
        {field('playlist', t('Playlist'))}
        <Field label={t('New tags, separated by commas')} hint={t('Left empty, the tags stay as they are.')}><Input value={tags} onChange={(e) => setTags(e.target.value)} /></Field>
        <Field label={t('Your own fields, one per line (name: value)')}><Textarea rows={3} value={custom} onChange={(e) => setCustom(e.target.value)} /></Field>
        {failure && <div className="error" role="alert">{failure}</div>}
      </form>
    </Dialog>
  )
}
