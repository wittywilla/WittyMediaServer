// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// /music/daily/<library>/<number>: one of the day's mixes, its picture made of up to four covers, and its songs.
import { Link, useNavigate, useParams } from 'react-router-dom'
import { num, t, tn } from '../../i18n'
import { IconMic, IconPlay } from '../../icons'
import { Button } from '../../ui/Button'
import { toast } from '../../ui/Toast'
import { getDailyMix, startQueue, type MusicSong } from '../api/client.generated'
import { useReload } from '../forms'
import { clock } from '../player/media'
import { useSession } from '../session'
import { useTitle } from '../ui/a11y'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { AHEAD_PATH, prepareAhead, useMayPrepare } from './ahead'
import { Cover, coverUrl } from './cover'
import { useNowSong } from './nowSong'
import { onQueue } from './queueVersion'
import { playQueued } from './request'
import { Shuffle } from './Shuffle'
import './music-lists.css'

export function DailyMixPage() {
  const { library = '', number = '' } = useParams()
  return <Mix key={library + '/' + number} library={library} number={number} />
}

function Mix({ library, number }: { library: string; number: string }) {
  const { http } = useSession()
  const go = useNavigate()
  const now = useNowSong()
  const got = useReload(() => getDailyMix(http, library, number))
  const mayPrepare = useMayPrepare(http, true)
  const name = t('Daily mix {n}', { n: num(Number(number)) })
  useTitle(name)
  if (!got.value) return got.failed ? <LoadFailed what={name} why={why(got.failed)} retry={got.reload}><Link className="btn" to={'/library/' + encodeURIComponent(library)}>{t('Back to music')}</Link></LoadFailed> : <Spinner />
  const { mix, items } = got.value
  const ids = items.map((s) => s.id)
  const play = (from: number, shuffle = false) => { void onQueue(http, (q) => startQueue(http, { items: ids, ...(shuffle ? { shuffle } : { start: from }) }, q)).then(() => playQueued(go), (e) => toast(why(e), { tone: 'danger' })) }
  const covers = mix.covers.flatMap((c) => (c.poster ? [c.poster] : [])).slice(0, 4)
  const line = (s: MusicSong) => [s.artist, s.album].filter(Boolean).join(' · ')
  return (
    <div className="ml-page">
      <header className="ml-head">
        <div className={'ml-mosaic' + (covers.length === 4 ? ' four' : '')} aria-hidden="true">
          {(covers.length === 4 ? covers : covers.slice(0, 1)).map((c) => <Cover key={c} src={coverUrl(c, { w: 480 })} title={name} />)}
          {!covers.length && <Cover src={undefined} title={name} />}
        </div>
        <div className="ml-about">
          <p className="ml-kind">{t('Made for you today')}</p>
          <h1>{name}</h1>
          {mix.artists.length > 0 && <p className="ml-second"><bdi>{mix.artists.join(', ')}</bdi></p>}
          <p className="ml-second">{tn('{count} song', '{count} songs', mix.songs)} · {clock(mix.runtimeMs / 1000)}</p>
          <div className="ml-actions">
            <Button variant="primary" icon={<IconPlay />} disabled={!ids.length} onClick={() => play(0)}>{t('Play')}</Button>
            <Button icon={<Shuffle />} disabled={!ids.length} onClick={() => play(0, true)}>{t('Shuffle')}</Button>
            {mayPrepare && ids.length > 0 && <Button icon={<IconMic />} onClick={() => void prepareAhead(http, ids, () => go(AHEAD_PATH))}>{t('Get ready for karaoke')}</Button>}
          </div>
        </div>
      </header>
      <ol className="ml-songs ml-play" aria-label={t('Songs')}>{items.map((s, i) => {
        const on = now.current?.id === s.id
        return (
          <li key={s.id}>
            <button type="button" aria-current={on ? 'true' : undefined} aria-label={t('Play {title}', { title: [s.title, s.artist].filter(Boolean).join(', ') })} onClick={() => play(i)}>
              <span className="ml-n">{num(i + 1)}</span>
              <Cover className="ml-art" src={s.pictures?.poster ? coverUrl(s.pictures.poster, { w: 96 }) : undefined} title={s.album ?? s.title} lazy />
              <span className="ml-words"><bdi className="ml-name">{s.title}</bdi><bdi className="ml-second">{line(s)}</bdi></span>
              <span className="ml-n">{s.runtimeMs ? clock(s.runtimeMs / 1000) : ''}</span>
            </button>
          </li>
        )
      })}</ol>
    </div>
  )
}
