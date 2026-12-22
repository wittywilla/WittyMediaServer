// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// /listen/:item: an audiobook. Its chapters (the tracks of a book, or the chapters inside one file), where to carry on,
// speed, a sleep timer and skipping. The sound is the app's own player in the corner; nothing plays until asked.

import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { useParams } from 'react-router-dom'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Select } from '../../ui/Field'
import { getAppChoices, getItem, listItems, startPlayback, stopPlayback, type Item, type PlaybackChapter } from '../api/client.generated'
import type { Http } from '../api/http'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { thisDevice } from '../player/device'
import { clock } from '../player/media'
import { mediaSpec } from '../player/mediaSpec'
import { usePlayerHost } from '../player/PlayerHost'
import { useSession } from '../session'
import { LoadFailed, PageHead, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import { setSleep, sleepState, onSleep } from './sleep'
import './read.css'

const SPEEDS = [0.75, 1, 1.25, 1.5, 1.75, 2, 2.5, 3]
const sound = () => document.querySelector<HTMLMediaElement>('.player-host video')
let speed = 1

type Book = { title: string; tracks: Item[]; chapters: PlaybackChapter[] }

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
  return { title: item.title, tracks, chapters }
}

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
  const sleep = useSyncExternalStore(onSleep, sleepState, sleepState)
  const [now, setNow] = useState<{ id: string; at: number; duration: number; paused: boolean } | null>(null)
  const [pace, setPace] = useState(speed)
  const element = useRef<HTMLMediaElement | null>(null)
  const playingId = host.playing?.id
  const track = book?.tracks.find((x) => x.id === playingId)

  const start = useCallback((trackId: string, atMs: number | undefined) => {
    const m = sound()
    if (m && playingId === trackId) {
      if (atMs !== undefined) m.currentTime = atMs / 1000
      void m.play().catch(() => {})
      return
    }
    host.register(mediaSpec(http, trackId, atMs))
  }, [host, http, playingId])

  const latest = useRef({ book, start })
  latest.current = { book, start }
  // The player's element is its own; it is read twice a second while this book plays, with no request to the server.
  useEffect(() => {
    if (!track) { setNow(null); element.current = null; return }
    let ended = false
    const read = () => {
      const m = sound()
      if (!m) return
      if (m !== element.current) { element.current = m; m.defaultPlaybackRate = speed; m.playbackRate = speed }
      setNow({ id: track.id, at: m.currentTime, duration: m.duration || 0, paused: m.paused })
      if (m.ended && !ended) {
        ended = true
        const list = latest.current.book?.tracks ?? []
        const next = list[list.findIndex((x) => x.id === track.id) + 1]
        if (next && sleepState().kind !== 'chapter') latest.current.start(next.id, 0)
      } else if (!m.ended) ended = false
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
  const skip = (by: number) => { const m = sound(); if (m) m.currentTime = Math.max(0, Math.min(m.duration || Infinity, m.currentTime + by)) }
  const toggle = () => { const m = sound(); if (!track || !m) return start(resume.id, resumeAt || 0); if (m.paused) void m.play().catch(() => {}); else m.pause() }
  const fastest = (choices.value?.maxSpeedPercent ?? 100) / 100

  // How many seconds are left of the chapter being heard, at this speed.
  const chapterLeft = () => {
    const m = sound()
    if (!m) return 0
    const c = inside.find((x) => m.currentTime * 1000 >= x.startMs && m.currentTime * 1000 < x.endMs)
    return Math.max(0, ((c ? c.endMs / 1000 : m.duration) - m.currentTime) / (m.playbackRate || 1))
  }
  const chooseSpeed = (x: number) => {
    speed = x
    setPace(x)
    const m = sound()
    if (track && m) { m.defaultPlaybackRate = x; m.playbackRate = x }
    if (sleepState().kind === 'chapter') setSleep('chapter', chapterLeft())
  }

  return (
    <>
      <PageHead title={book.title} />
      <Section title={t('Player')}>
        <p role="status" className="rd-now">
          {track ? <>{inside[chapter]?.title ?? track.title} · {clock(now?.at ?? 0)} / {clock(now?.duration ?? 0)}</>
            : resumeAt ? t('Stopped at {time} in {chapter}', { time: clock(resumeAt / 1000), chapter: resume.title }) : resume.title}
        </p>
        <div className="rd-controls">
          {track && <Button onClick={() => skip(-30)}>{t('Back {n} seconds', { n: 30 })}</Button>}
          {track && <Button onClick={() => skip(-15)}>{t('Back {n} seconds', { n: 15 })}</Button>}
          <Button variant="primary" size="big" onClick={toggle}>{!track ? (resumeAt ? t('Resume') : t('Play')) : now?.paused ? t('Play') : t('Pause')}</Button>
          {track && <Button onClick={() => skip(15)}>{t('Forward {n} seconds', { n: 15 })}</Button>}
          {track && <Button onClick={() => skip(30)}>{t('Forward {n} seconds', { n: 30 })}</Button>}
        </div>
        <div className="rd-controls">
          <Field label={t('Speed')}>
            <Select value={String(pace)} onChange={(e) => chooseSpeed(Number(e.target.value))}
              options={SPEEDS.filter((x) => x === 1 || x <= fastest).map((x) => ({ value: String(x), label: x === 1 ? t('Normal') : `${x}×` }))} />
          </Field>
          <Field label={t('Sleep timer')}>
            <Select value={sleep.kind} disabled={!track} onChange={(e) => setSleep(e.target.value, e.target.value === 'chapter' ? chapterLeft() : Number(e.target.value) * 60)}
              options={[{ value: 'off', label: t('Off') }, ...[15, 30, 45, 60].map((n) => ({ value: String(n), label: t('{n} minutes', { n }) })), { value: 'chapter', label: t('End of chapter') }]} />
          </Field>
        </div>
      </Section>
      <Section title={t('Chapters')}>
        <ol className="rd-chapters">
          {inside.length
            ? inside.map((c, n) => <li key={n}><button type="button" className="btn ghost rd-entry" aria-current={n === chapter ? 'true' : undefined} onClick={() => start(book.tracks[0].id, c.startMs)}>
                <span>{c.title || t('Chapter {n}', { n: n + 1 })}</span><span className="muted">{clock(c.startMs / 1000)}</span></button></li>)
            : book.tracks.map((x) => <li key={x.id}><button type="button" className="btn ghost rd-entry" aria-current={x.id === (track?.id ?? resume.id) ? 'true' : undefined}
                onClick={() => start(x.id, x.progress && !x.progress.watched ? x.progress.positionMs : 0)}>
                <span>{x.title}</span><span className="muted">{x.progress?.watched ? t('Finished') : x.runtimeMs ? clock(x.runtimeMs / 1000) : ''}</span></button></li>)}
        </ol>
      </Section>
    </>
  )
}
