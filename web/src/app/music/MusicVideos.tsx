// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// /music/videos: every music video, the newest first as a shelf and the rest by artist, with a search. Under each, the
// song it is tied to. Those who may change the ties get them, and what the server suggests, here.
import { useCallback, useEffect, useRef, useState } from 'react'
import { Link } from 'react-router-dom'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input } from '../../ui/Field'
import { toast } from '../../ui/Toast'
import {
  getItem, getMusicLinks, getMusicSuggestions, getPicturePath, listMusicVideos, tieMusic, untieMusic,
  type MusicLinkView, type MusicVideoCard,
} from '../api/client.generated'
import { BASE, type Http } from '../api/http'
import { useChanges } from '../events'
import { clock, playPath } from '../player/media'
import { useSession } from '../session'
import { LoadFailed, PageHead, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import { mayTie } from './linkModel'
import { names } from './names'
import { HOW, Side, TieDialog } from './TieDialog'
import './music.css'

const PAGE = 24

export function MusicVideosPage() {
  const { http } = useSession()
  const [q, setQ] = useState('')
  const [search, setSearch] = useState('')
  const [got, setGot] = useState<{ videos: MusicVideoCard[]; more: boolean } | null>(null)
  const [latest, setLatest] = useState<MusicVideoCard[]>([])
  const [failed, setFailed] = useState<unknown>(null)
  const [may, setMay] = useState(false)
  const [suggested, setSuggested] = useState<MusicLinkView[]>([])
  const [tying, setTying] = useState('')
  const [again, setAgain] = useState(0)
  const asked = useRef(0)

  useEffect(() => { const id = window.setTimeout(() => setSearch(q.trim()), 250); return () => window.clearTimeout(id) }, [q])
  const load = useCallback((offset: number) => {
    const n = ++asked.current
    listMusicVideos(http, { search: search || undefined, limit: PAGE, offset }).then(
      (r) => { if (n === asked.current) { setFailed(null); setGot((was) => ({ videos: offset && was ? [...was.videos, ...r.videos] : r.videos, more: r.more })) } },
      (e) => { if (n === asked.current) setFailed(e) })
  }, [http, search])
  useEffect(() => { setGot(null); load(0) }, [load, again])
  useEffect(() => { listMusicVideos(http, { sort: 'latest', limit: 12 }).then((r) => setLatest(r.videos), () => {}) }, [http, again])
  useChanges(['libraries'], () => setAgain((n) => n + 1))

  // Whether this person may change ties: the server says, for any one video.
  const first = got?.videos[0]?.video.id
  useEffect(() => {
    if (!first || may) return
    getMusicLinks(http, first).then((l) => setMay(mayTie(l)), () => {})
  }, [http, first, may])
  useEffect(() => { if (may) getMusicSuggestions(http, { limit: 20 }).then((l) => setSuggested(l.links), () => {}) }, [http, may, again])

  const answer = async (l: MusicLinkView, yes: boolean) => {
    try {
      if (yes) await tieMusic(http, { songId: l.songId, videoId: l.videoId })
      else await untieMusic(http, { song: l.songId, video: l.videoId })
      toast(yes ? t('Tied') : t('Untied'), { tone: 'ok' })
      setSuggested((was) => was.filter((x) => x !== l))
      if (yes) setAgain((n) => n + 1)
    } catch (e) { toast(why(e), { tone: 'danger' }) }
  }

  const tiles = (videos: MusicVideoCard[], className: string) => (
    <ul className={className}>{videos.map((v) => <Tile key={v.video.id} http={http} v={v} tie={may ? () => setTying(v.video.id) : undefined} />)}</ul>
  )
  return (
    <>
      <PageHead title={t('Music videos')} />
      <Field label={t('Find a music video')}><Input type="search" value={q} onChange={(e) => setQ(e.target.value)} placeholder={t('Title or artist')} /></Field>
      {!search && !!latest.length && <Section title={t('Newest music videos')}>{tiles(latest, 'mu-videos mu-videos-shelf')}</Section>}
      {!search && !!suggested.length && <Section title={t('Suggested ties')}>
        <ul className="mu-ties">{suggested.map((l) => <li key={l.songId + ':' + l.videoId}>
          <Side s={l.video} /><Side s={l.song} />
          <span className="mu-sub">{t(HOW[l.how] ?? '')}</span>
          <Button size="sm" variant="primary" aria-label={t('Tie {title}', { title: l.video.title })} onClick={() => void answer(l, true)}>{t('Tie')}</Button>
          <Button size="sm" variant="ghost" onClick={() => void answer(l, false)}>{t('Not this one')}</Button>
        </li>)}</ul>
      </Section>}
      <Section title={search ? t('Found') : t('By artist')}>
        {failed ? <LoadFailed what={t('Music videos')} why={why(failed)} retry={() => load(0)} />
          : !got ? <Spinner />
          : !got.videos.length ? <p role="status">{search ? t('Nothing was found.') : t('No music videos yet.')}</p>
          : tiles(got.videos, 'mu-videos')}
        {got?.more && <Button onClick={() => load(got.videos.length)}>{t('Show more')}</Button>}
      </Section>
      {tying && <TieDialog http={http} itemId={tying} close={() => { setTying(''); setAgain((n) => n + 1) }} />}
    </>
  )
}

function Tile({ http, v, tie }: { http: Http; v: MusicVideoCard; tie?: () => void }) {
  const [picture, setPicture] = useState('')
  const box = useRef<HTMLLIElement>(null)
  // The picture is asked for only once the tile comes into view.
  useEffect(() => {
    const el = box.current
    if (!el) return
    const seen = new IntersectionObserver((all) => {
      if (!all.some((e) => e.isIntersecting)) return
      seen.disconnect()
      getItem(http, v.video.id).then((i) => setPicture(i.pictures?.thumbnail ?? i.pictures?.backdrop ?? i.pictures?.poster ?? ''), () => {})
    })
    seen.observe(el)
    return () => seen.disconnect()
  }, [http, v.video.id])
  return (
    <li ref={box}>
      <Link to={playPath(v.video.id)} className="mu-video">
        {picture ? <img src={BASE + getPicturePath(picture, { w: 480 })} alt="" loading="lazy" /> : <span className="mu-noart" aria-hidden="true">♪</span>}
        <bdi className="mu-title">{v.video.title}</bdi>
        <span className="mu-sub">{names([v.video.artist, !!v.video.runtimeSec && clock(v.video.runtimeSec)])}</span>
      </Link>
      {v.song && <Link to={playPath(v.song.id)} className="btn sm ghost" aria-label={t('Play the song {title}', { title: v.song.title })}>{t('Play the song')}</Link>}
      {tie && <Button size="sm" variant="ghost" aria-label={t('Ties of {title}', { title: v.video.title })} onClick={tie}>{v.song ? t('Change the tie') : t('Tie to a song')}</Button>}
    </li>
  )
}
