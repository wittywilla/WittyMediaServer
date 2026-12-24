// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// /listen/:item: an audiobook. Its chapters (the tracks of a book, or the chapters inside one file), where to carry on,
// speed, a sleep timer and skipping. The sound is the app's own player in the corner; nothing plays until asked.

import { useCallback, useEffect, useState, useSyncExternalStore, type CSSProperties } from 'react'
import { useParams } from 'react-router-dom'
import { t, tn } from '../../i18n'
import { IconBack15, IconCheck, IconForward30, IconPause, IconPlay } from '../../icons'
import { IconButton } from '../../ui/Button'
import { Field, Select } from '../../ui/Field'
import { getAppChoices, getItem, listItems, startPlayback, stopPlayback, type Item, type PlaybackChapter } from '../api/client.generated'
import type { Http } from '../api/http'
import { chooseSpeed, listening, onListening, setBook, setSleep, speedNow } from '../audio/book'
import { playerMedia } from '../audio/handle'
import { useChanges } from '../events'
import { Cover, coverUrl } from '../music/cover'
import { useReload } from '../forms'
import { thisDevice } from '../player/device'
import { clock } from '../player/media'
import { TimedBookmarks, type Place } from '../player/TimedBookmarks'
import { mediaSpec } from '../player/mediaSpec'
import { usePlayerHost } from '../player/PlayerHost'
import { useSession } from '../session'
import { LoadFailed, PageHead, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import './read.css'

const SPEEDS = [0.75, 1, 1.25, 1.5, 1.75, 2, 2.5, 3]

type Book = { id: string; title: string; author?: string; picture?: string; tracks: Item[]; chapters: PlaybackChapter[] }

async function loadBook(http: Http, id: string): Promise<Book> {
  let item = await getItem(http, id)
  // A chapter's own address opens its whole book.
  if (item.kind === 'track' && item.parentId) item = await getItem(http, item.parentId)
  let tracks = [item]
  if (item.kind !== 'track') {
    const all: Item[] = []
    let cursor: string | undefined
    do {
      const got = await listItems(http, { parent: item.id, limit: 200, ...(cursor ? { cursor } : {}) })
      all.push(...got.items)
      cursor = got.nextCursor
    } while (cursor && all.length < 2000)
    tracks = all.filter((x) => x.kind === 'track').sort((a, b) => (a.index ?? 0) - (b.index ?? 0) || a.title.localeCompare(b.title, undefined, { numeric: true }))
  }
  let chapters: PlaybackChapter[] = []
  if (tracks.length === 1) {
    // One file: the chapters inside it are known from asking how to play it. It is stopped at once; nothing sounds.
    try {
      const p = await startPlayback(http, tracks[0].id, { device: thisDevice() })
      chapters = p.chapters
      if (p.id) await stopPlayback(http, p.id)
    } catch { /* no chapters to show; playing says what is wrong */ }
  }
  const author = item.parentId ? (await getItem(http, item.parentId).catch(() => null))?.title : undefined
  return { id: item.id, title: item.title, author, picture: item.pictures?.poster, tracks, chapters }
}

// The two jumps the app's icons have none of, drawn as its 15 back and 30 forward are.
const Jump = ({ back, n }: { back: boolean; n: number }) => (
  <svg viewBox="0 0 24 24" width="1.5rem" height="1.5rem" fill="currentColor" aria-hidden="true">
    <path transform={back ? undefined : 'matrix(-1 0 0 1 24 0)'} d="M12 4V1L7 5l5 4V6a7.5 7.5 0 11-7.5 7.5h-2A9.5 9.5 0 1012 4z" />
    <text x="12" y="16.6" textAnchor="middle" fontSize="7.4" fontWeight="700" fontFamily="inherit">{n}</text>
  </svg>
)

export function ListenRoute() {
  const { item = '' } = useParams()
  return <Listen key={item} id={item} />
}

function Listen({ id }: { id: string }) {
  const { http } = useSession()
  const host = usePlayerHost()
  const { value: book, failed, reload } = useReload(() => loadBook(http, id))
  const choices = useReload(() => getAppChoices(http))
  // Places kept elsewhere. A one-file book is left alone: reading it again would ask to play it again.
  useChanges(['progress'], () => { if (!host.playing && (book?.tracks.length ?? 0) > 1) reload() })
  const { sleep, speed } = useSyncExternalStore(onListening, listening, listening)
  const [now, setNow] = useState<{ id: string; at: number; duration: number; paused: boolean } | null>(null)
  const playingId = host.playing?.id
  const track = book?.tracks.find((x) => x.id === playingId)
  const fastest = (choices.value?.maxSpeedPercent ?? 100) / 100

  // What the keeper needs to go on by itself, after this page is left too.
  const hand = useCallback(() => {
    if (book) setBook({ files: book.tracks.map((x) => x.id), chapters: book.tracks.length === 1 ? book.chapters : [], maxSpeed: fastest })
  }, [book, fastest])
  useEffect(() => {
    if (!track) return
    hand()
    const m = playerMedia()
    if (m) m.defaultPlaybackRate = m.playbackRate = speedNow()
  }, [track, hand])

  const start = useCallback((trackId: string, atMs: number | undefined) => {
    hand()
    const m = playerMedia()
    if (m && playingId === trackId) {
      if (atMs !== undefined) m.currentTime = atMs / 1000
      void m.play().catch(() => {})
      return
    }
    host.register(mediaSpec(http, trackId, atMs))
  }, [hand, host, http, playingId])

  // The player's element is read twice a second while this book plays, with no request to the server.
  useEffect(() => {
    if (!track) { setNow(null); return }
    const read = () => {
      const m = playerMedia()
      if (m) setNow({ id: track.id, at: m.currentTime, duration: m.duration || 0, paused: m.paused })
    }
    read()
    const timer = window.setInterval(read, 500)
    return () => window.clearInterval(timer)
  }, [track])

  if (failed && !book) return <LoadFailed what={t('This audiobook')} why={why(failed)} retry={reload} />
  if (!book) return <Spinner />
  if (!book.tracks.length) return <><PageHead title={book.title} /><p role="status">{t('There is nothing to listen to here.')}</p></>

  // Where to carry on: the last chapter left part way, else the first not finished.
  const resume = [...book.tracks].reverse().find((x) => x.progress && !x.progress.watched && x.progress.positionMs > 0)
    ?? book.tracks.find((x) => !x.progress?.watched) ?? book.tracks[0]
  const resumeAt = resume.progress && !resume.progress.watched ? resume.progress.positionMs : 0
  const inside = book.tracks.length === 1 ? book.chapters : []
  const here = now ? now.at * 1000 : resumeAt
  const chapter = inside.findIndex((c) => here >= c.startMs && here < c.endMs)
  const skip = (by: number) => { const m = playerMedia(); if (m) m.currentTime = Math.max(0, Math.min(m.duration || Infinity, m.currentTime + by)) }
  // Where a new bookmark goes: what is playing, else where to carry on. Named by its chapter's file, with its number.
  const marked = () => {
    const file = track ?? resume
    const at = track ? playerMedia()?.currentTime ?? now?.at ?? 0 : resumeAt / 1000
    return { item: file.id, seconds: Math.floor(at), ...(book.tracks.length > 1 ? { track: book.tracks.indexOf(file) } : {}) }
  }
  const goTo = (p: Place) => { const file = book.tracks[p.track ?? 0] ?? book.tracks[0]; start(file.id, p.seconds * 1000) }
  const toggle = () => { const m = playerMedia(); if (!track || !m) return start(resume.id, resumeAt || 0); if (m.paused) void m.play().catch(() => {}); else m.pause() }

  const total = book.tracks.reduce((sum, x) => sum + (x.runtimeMs ?? 0), 0) / 1000
  const count = inside.length || book.tracks.length
  const length = now?.duration ?? 0
  return (
    // While this page plays the book it is the player: the one in the corner steps aside (read.css).
    <div className={track ? 'rd-listen rd-listen-live' : 'rd-listen'}>
      <div className="rd-deck">
        <Cover className="rd-cover" src={book.picture ? coverUrl(book.picture, { w: 480 }) : undefined} title={book.title} />
        <PageHead title={book.title} desc={<>
          {book.author && <bdi className="rd-author">{book.author}</bdi>}
          <span>{[tn('{count} chapter', '{count} chapters', count), total > 0 && clock(total)].filter(Boolean).join(' · ')}</span>
        </>} />
        <p role="status" className="rd-now">
          {track ? inside[chapter]?.title ?? track.title
            : resumeAt ? t('Stopped at {time} in {chapter}', { time: clock(resumeAt / 1000), chapter: resume.title }) : resume.title}
        </p>
        {track && length > 0 && <div className="rd-seek">
          <span>{clock(now?.at ?? 0)}</span>
          <input type="range" className="range" min={0} max={Math.floor(length)} step={1} value={Math.min(Math.floor(now?.at ?? 0), Math.floor(length))}
            style={{ '--pct': `${((now?.at ?? 0) / length) * 100}%` } as CSSProperties}
            aria-label={t('Seek')} aria-valuetext={t('{now} of {total}', { now: clock(now?.at ?? 0), total: clock(length) })}
            onChange={(e) => { const m = playerMedia(); if (m) { m.currentTime = Number(e.target.value); setNow((was) => was && { ...was, at: m.currentTime }) } }} />
          <span>{clock(length)}</span>
        </div>}
        <div className="rd-controls rd-transport">
          {track && <IconButton label={t('Back {n} seconds', { n: 30 })} onClick={() => skip(-30)}><Jump back n={30} /></IconButton>}
          {track && <IconButton label={t('Back {n} seconds', { n: 15 })} onClick={() => skip(-15)}><IconBack15 /></IconButton>}
          <IconButton label={!track ? (resumeAt ? t('Resume') : t('Play')) : now?.paused ? t('Play') : t('Pause')} variant="primary" round hideTip className="rd-play" onClick={toggle}>
            {!track || now?.paused ? <IconPlay /> : <IconPause />}
          </IconButton>
          {track && <IconButton label={t('Forward {n} seconds', { n: 15 })} onClick={() => skip(15)}><Jump back={false} n={15} /></IconButton>}
          {track && <IconButton label={t('Forward {n} seconds', { n: 30 })} onClick={() => skip(30)}><IconForward30 /></IconButton>}
        </div>
        <div className="rd-controls">
          <Field label={t('Speed')}>
            <Select value={String(Math.min(speed, fastest))} onChange={(e) => chooseSpeed(Number(e.target.value))}
              options={SPEEDS.filter((x) => x <= 1 || x <= fastest).map((x) => ({ value: String(x), label: x === 1 ? t('Normal') : `${x}×` }))} />
          </Field>
          <Field label={t('Sleep timer')}>
            <Select value={sleep.kind} disabled={!track} onChange={(e) => setSleep(e.target.value)}
              options={[{ value: 'off', label: t('Off') }, ...[15, 30, 45, 60].map((n) => ({ value: String(n), label: t('{n} minutes', { n }) })), { value: 'chapter', label: t('End of chapter') }]} />
          </Field>
        </div>
        {sleep.until && <p className="muted" role="status">{t('Playback stops at {time}', { time: new Date(sleep.until).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' }) })}</p>}
      </div>
      <div className="rd-side">
        <Section title={t('Chapters')}>
          <ol className="rd-chapters">
            {inside.length
              ? inside.map((c, n) => <Chapter key={n} n={n + 1} title={c.title || t('Chapter {n}', { n: n + 1 })} time={clock(c.startMs / 1000)} current={n === chapter} onClick={() => start(book.tracks[0].id, c.startMs)} />)
              : book.tracks.map((x, n) => {
                const part = x.progress && !x.progress.watched && x.runtimeMs ? x.progress.positionMs / x.runtimeMs : 0
                return <Chapter key={x.id} n={n + 1} title={x.title} time={x.runtimeMs ? clock(x.runtimeMs / 1000) : ''} done={x.progress?.watched} part={part}
                  current={x.id === (track?.id ?? resume.id)} onClick={() => start(x.id, x.progress && !x.progress.watched ? x.progress.positionMs : 0)} />
              })}
          </ol>
        </Section>
        <Section title={t('Bookmarks')}>
          <TimedBookmarks key={book.id} item={book.id} here={marked} go={goTo} chapter={book.tracks.length > 1 ? (n) => book.tracks[n]?.title ?? t('Chapter {n}', { n: n + 1 }) : undefined} />
        </Section>
      </div>
    </div>
  )
}

// One chapter: its number, its name, how long it is; a tick when it was heard, and a line for how far it was.
function Chapter({ n, title, time, current, done, part = 0, onClick }: { n: number; title: string; time: string; current: boolean; done?: boolean; part?: number; onClick: () => void }) {
  return (
    <li>
      <button type="button" className="btn ghost rd-entry" aria-current={current ? 'true' : undefined} onClick={onClick}>
        <span className="rd-n" aria-hidden="true">{n}</span>
        <span className="rd-name" dir="auto">{title}</span>
        {done && <span className="rd-done"><IconCheck /><span className="sr-only">{t('Finished')}</span></span>}
        <span className="rd-time">{time}</span>
        {part > 0 && <i className="rd-part" style={{ inlineSize: `${Math.min(100, part * 100)}%` }} />}
      </button>
    </li>
  )
}
