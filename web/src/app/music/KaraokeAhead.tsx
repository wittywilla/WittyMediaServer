// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// /music/karaoke: the songs this person chose to have ready to sing to, how far each is, and the room they take. Songs
// are chosen where they are listed: a song's own menu, and the menu of an album or an artist.
import { useEffect, useRef, useState } from 'react'
import { Link, useNavigate } from 'react-router-dom'
import { num, t, tn, tx } from '../../i18n'
import { IconCheck, IconClose, IconMic, IconRefresh } from '../../icons'
import { Button, IconButton } from '../../ui/Button'
import { EmptyState } from '../../ui/EmptyState'
import { Notice } from '../../ui/Notice'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { chooseKaraokeAhead, clearKaraokeAhead, getKaraokeAhead, getKaraokeStatus, removeKaraokeAhead, startQueue, type KaraokeAheadSong } from '../api/client.generated'
import { useReload } from '../forms'
import { useSession } from '../session'
import { LoadFailed, PageHead, Spinner } from '../ui/parts'
import { why } from '../words'
import { Cover, coverUrl } from './cover'
import { onQueue } from './queueVersion'
import { playToSing } from './request'
import './music-lists.css'

const SOON_MS = 4000, LATER_MS = 20_000

const size = (n: number) => (n >= 1 << 30 ? t('{size} GB', { size: num(n / (1 << 30), { maximumFractionDigits: 1 }) }) : t('{size} MB', { size: num(Math.round(n / (1 << 20))) }))

function stateWords(s: KaraokeAheadSong) {
  switch (s.state) {
    case 'ready': return t('Ready to sing')
    case 'making': return s.progress === undefined ? t('Being made') : t('Being made: {n}%', { n: num(s.progress) })
    case 'cleared': return t('Removed to make room')
    case 'failed': return tx(s.message) || t('Couldn’t be made')
    default: return t('Waiting')
  }
}

export function KaraokeAheadPage() {
  const { http } = useSession()
  const go = useNavigate()
  const list = useReload(() => getKaraokeAhead(http))
  const room = useReload(() => getKaraokeStatus(http))
  const [busy, setBusy] = useState('')
  const rows = useRef<HTMLUListElement | null>(null)
  const all = list.value
  const making = !!all?.songs.some((s) => s.state === 'making')
  // Asked again while songs wait, and only while somebody looks.
  const again = useRef(() => {})
  again.current = () => { list.reload(); room.reload() }
  const waits = !!all?.waiting
  useEffect(() => {
    if (!waits) return
    const timer = window.setInterval(() => { if (!document.hidden) again.current() }, making ? SOON_MS : LATER_MS)
    return () => window.clearInterval(timer)
  }, [waits, making])

  const doing = async (id: string, work: () => Promise<unknown>) => {
    setBusy(id)
    try { await work(); return true } catch (e) { toast(why(e), { tone: 'danger' }); return false } finally { setBusy(''); again.current() }
  }
  const remove = async (s: KaraokeAheadSong, at: number) => {
    if (!await doing(s.song.id, () => removeKaraokeAhead(http, s.song.id))) return
    toast(t('{title} is off the list', { title: s.song.title }), { tone: 'ok' })
    // The row is gone: the focus goes to the one that takes its place.
    const left = Array.from(rows.current?.querySelectorAll<HTMLElement>('[data-remove]') ?? [])
    ;(left[at + 1] ?? left[at - 1])?.focus()
  }
  const clear = async () => {
    if (!await ask({ title: t('Clear this list?'), body: t('Nothing more is made for it. What was made already stays until its room is needed.'), confirm: t('Clear'), danger: true })) return
    await doing('all', () => clearKaraokeAhead(http))
  }
  const retry = (ids: string[]) => doing('again', () => chooseKaraokeAhead(http, { itemIds: ids }))
  const sing = (id: string) => { void onQueue(http, (q) => startQueue(http, { items: [id] }, q)).then(() => playToSing(id, go), (e) => toast(why(e), { tone: 'danger' })) }

  const undone = all?.songs.filter((s) => s.state === 'failed' || s.state === 'cleared').map((s) => s.song.id) ?? []
  const used = room.value
  const most = used ? used.cacheMb * 1048576 : 0
  return (
    <div className="ml-page">
      <PageHead title={t('Ready for karaoke')} desc={t('Songs your server gets ready to sing to, one after another, while nobody plays anything.')}
        actions={!!all?.songs.length && <>
          {all.mayChoose && undone.length > 0 && <Button icon={<IconRefresh />} busy={busy === 'again'} onClick={() => void retry(undone)}>{t('Try those again')}</Button>}
          <Button busy={busy === 'all'} onClick={() => void clear()}>{t('Clear the list')}</Button>
        </>} />
      {list.failed && !all ? <LoadFailed what={t('The karaoke list')} why={why(list.failed)} retry={list.reload} /> : !all ? <Spinner /> : <>
        <div className="ml-facts">
          <dl>
            <div><dt>{t('Ready')}</dt><dd>{num(all.ready)}</dd></div>
            <div><dt>{t('Waiting')}</dt><dd>{num(all.waiting)}</dd></div>
            {all.failed > 0 && <div><dt>{t('Couldn’t be made')}</dt><dd>{num(all.failed)}</dd></div>}
          </dl>
          {used && <div className="ml-room">
            <span id="ml-room">{most ? t('{used} of {size} used', { used: size(used.usedBytes), size: size(most) }) : t('{size} used', { size: size(used.usedBytes) })}</span>
            {most > 0 && <progress max={most} value={Math.min(most, used.usedBytes)} aria-labelledby="ml-room" />}
            <small>{tn('For {count} song, everybody’s together', 'For {count} songs, everybody’s together', used.songs)}</small>
          </div>}
        </div>
        {!all.mayChoose && <Notice title={t('You can’t add songs')}>{t('This server only lets an administrator have karaoke versions made.')}</Notice>}
        {all.full && <Notice tone="warn" title={t('The room for karaoke is full')}>{t('The songs that wait go on when there is room again.')}</Notice>}
        {!all.songs.length ? <EmptyState icon={<IconMic />} title={t('No songs yet')} text={t('Open the menu of a song, an album or an artist and choose “Get ready for karaoke”.')} />
          : <ul className="ml-songs" ref={rows}>{all.songs.map((s, i) => {
            const { song } = s
            const words = stateWords(s)
            return (
              <li key={song.id} data-state={s.state}>
                <Cover className="ml-art" src={song.pictures?.poster ? coverUrl(song.pictures.poster, { w: 96 }) : undefined} title={song.title} lazy />
                <span className="ml-words">
                  <Link className="ml-name" to={song.albumId ? '/item/' + encodeURIComponent(song.albumId) : '/item/' + encodeURIComponent(song.id)}><bdi>{song.title}</bdi></Link>
                  {song.artist && <span className="ml-second"><bdi>{song.artist}</bdi></span>}
                </span>
                <span className="ml-state">
                  <span>{s.state === 'ready' && <IconCheck />}{words}</span>
                  {s.state === 'making' && <progress max={100} value={s.progress} aria-label={t('How far {title} is', { title: song.title })} />}
                </span>
                {s.state === 'ready' ? <Button size="sm" variant="primary" icon={<IconMic />} aria-label={t('Sing {title}', { title: song.title })} onClick={() => sing(song.id)}>{t('Sing')}</Button>
                  : all.mayChoose && (s.state === 'failed' || s.state === 'cleared') ? <Button size="sm" aria-label={t('Try {title} again', { title: song.title })} disabled={!!busy} onClick={() => void retry([song.id])}>{t('Try again')}</Button> : <span />}
                <IconButton data-remove label={t('Take {title} off the list', { title: song.title })} disabled={busy === song.id} onClick={() => void remove(s, i)}><IconClose /></IconButton>
              </li>
            )
          })}</ul>}
        {all.waiting >= all.most && <p className="muted">{t('{n} songs can wait at once. Add more when some are done.', { n: num(all.most) })}</p>}
      </>}
    </div>
  )
}
