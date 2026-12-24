// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useCallback, useEffect, useRef, useState, type KeyboardEvent, type RefObject } from 'react'
import { num, t, tx } from '../../i18n'
import { IconClose } from '../../icons'
import { isBackKey } from '../../ui/spatial'
import { toast } from '../../ui/Toast'
import { getLyrics, setLyricsOffset, type Lyrics } from '../api/client.generated'
import type { Http } from '../api/http'
import { Spinner } from '../ui/parts'
import { why } from '../words'
import { lineAt, NUDGE_MS, nudged, placeOf, unsettled } from './lyrics'
import { clock } from './media'
import './lyrics.css'

// The words beside a song or a music video as it plays. A video tied to a song has that song's lyrics, so what is
// fetched or corrected for either is there for both; the timing starts where the song starts in the video, and each
// person can move it for themselves. Nothing is looked up online until someone opens this.

const LOOK_MS = 100
const AGAIN_MS = 3000
const AGAIN_TIMES = 20
// Scrolled by hand, the list is left where it was put for a while.
const HELD_MS = 4000

/** `place` and `seek` are the title's own clock in seconds, for a player whose element starts partway; without them the element's clock is the title's. */
export function LyricsPanel({ http, itemId, video, place, seek, isVideo, close, takeFocus = true }: { http: Http; itemId: string; video: RefObject<HTMLMediaElement | null>; place?: () => number; seek?: (place: number) => void; isVideo: boolean; close: () => void; takeFocus?: boolean }) {
  const [lyrics, setLyrics] = useState<Lyrics | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [offset, setOffset] = useState(0)
  const [index, setIndex] = useState(-1)
  const list = useRef<HTMLOListElement>(null)
  const box = useRef<HTMLElement>(null)
  const held = useRef(0)
  const moving = useRef(false)

  useEffect(() => { if (takeFocus) box.current?.focus({ preventScroll: true }) }, []) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    let on = true, timer = 0, times = 0
    const ask = async () => {
      try {
        const now = await getLyrics(http, itemId, { fetch: true })
        if (!on) return
        setLyrics(now); setFailed(null)
        // A person moving the words isn't pulled back by an older answer.
        if (!moving.current) setOffset(now.offsetMs)
        if (unsettled(now) && ++times < AGAIN_TIMES) timer = window.setTimeout(ask, AGAIN_MS)
      } catch (e) { if (on) setFailed(e) }
    }
    void ask()
    return () => { on = false; window.clearTimeout(timer) }
  }, [http, itemId])

  // The latest of the title's clock, for the timer that outlives a render.
  const now = useRef({ place, seek })
  now.current = { place, seek }
  const lines = lyrics?.synced ? lyrics.lines : undefined
  useEffect(() => {
    if (!lines?.length) return
    const look = () => { if (!document.hidden && video.current) setIndex(lineAt(lines, (now.current.place ? now.current.place() : video.current.currentTime) * 1000 - offset)) }
    look()
    const timer = window.setInterval(look, LOOK_MS)
    return () => window.clearInterval(timer)
  }, [lines, offset, video])
  useEffect(() => {
    const all = list.current
    const line = all?.children[index] as HTMLElement | undefined
    if (!all || !line || performance.now() < held.current) return
    const still = matchMedia('(prefers-reduced-motion: reduce)').matches
    all.scrollTo({ top: line.offsetTop - all.clientHeight / 2 + line.clientHeight / 2, behavior: still ? 'auto' : 'smooth' })
  }, [index])

  // Several presses in a row are one change to save: the last.
  const saving = useRef(0)
  const wanted = useRef<number | undefined>(undefined)
  const send = useCallback(async () => {
    saving.current = 0
    try { await setLyricsOffset(http, itemId, { offsetMs: wanted.current }) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }, [http, itemId])
  useEffect(() => () => { if (saving.current) { window.clearTimeout(saving.current); void send() } }, [send])
  const move = (to: number, keep: number | undefined) => {
    moving.current = true
    setOffset(to)
    wanted.current = keep
    window.clearTimeout(saving.current)
    saving.current = window.setTimeout(() => void send(), 500)
  }

  const start = lyrics?.startMs ?? 0
  const moved = offset - start
  const nudge = (by: number) => { const to = nudged(offset, start, by); move(to, to) }
  const hold = () => { held.current = performance.now() + HELD_MS }
  const keys = (e: KeyboardEvent) => { if (e.key === 'Escape' || isBackKey(e)) { e.preventDefault(); e.stopPropagation(); close() } }
  const words = !!lines?.length || !!lyrics?.plain
  return (
    <section className="ap-lyrics" ref={box} tabIndex={-1} aria-label={t('Lyrics')} onKeyDown={keys}>
      <header className="ap-lyrics-head">
        <h2>{t('Lyrics')}</h2>
        <button type="button" className="ap-pill" onClick={close} aria-label={t('Hide the lyrics')}><IconClose /></button>
      </header>
      {failed ? <p className="ap-none" role="alert">{why(failed)}</p> : !lyrics ? <Spinner /> : lyrics.instrumental ? <p className="ap-none">{t('This one has no words.')}</p> : !words && (
        <p className="ap-none">{lyrics.failed ? tx(lyrics.failed) : lyrics.retry ? t('Looking for the words…') : isVideo && !lyrics.songId ? t('This video isn’t tied to a song, and has no lyrics file beside it.') : t('No lyrics for this song')}</p>
      )}
      {lyrics && !lyrics.instrumental && (lines?.length
        ? <ol className="ap-lines" ref={list} onWheel={hold} onTouchMove={hold} onPointerDown={hold} onKeyDown={hold}>
            {lines.map((line, i) => (
              <li key={i} className={i === index ? 'now' : 'd' + Math.min(3, Math.abs(i - index))}>
                <button type="button" aria-current={i === index ? 'true' : undefined} aria-label={t('{time}: {words}', { time: clock(placeOf(line, offset)), words: line.text || t('a break') })}
                  onClick={() => { const v = video.current; if (v) { if (seek) seek(placeOf(line, offset)); else v.currentTime = placeOf(line, offset); held.current = 0 } }}>
                  <bdi>{line.text || '♪'}</bdi>
                </button>
              </li>
            ))}
          </ol>
        : lyrics.plain && <pre className="ap-lines ap-plain" tabIndex={0} dir="auto">{lyrics.plain}</pre>)}
      {!!lines?.length && (
        <div className="ap-timing" role="group" aria-label={t('Timing')}>
          <button type="button" className="ap-pill" title={t('The words come sooner')} onClick={() => nudge(-NUDGE_MS)}>{t('Sooner')}</button>
          <span aria-live="polite">{moved === 0 ? t('On time') : t('{seconds} s', { seconds: num(moved / 1000, { minimumFractionDigits: 2, maximumFractionDigits: 2, signDisplay: 'always' }) })}</span>
          <button type="button" className="ap-pill" title={t('The words come later')} onClick={() => nudge(NUDGE_MS)}>{t('Later')}</button>
          {moved !== 0 && <button type="button" className="ap-pill" onClick={() => move(start, undefined)}>{t('Reset')}</button>}
        </div>
      )}
      {lyrics?.timing === 'set' && <p className="ap-none">{t('Timed by listening to the song')}</p>}
      {words && lyrics?.creditName && <p className="ap-none">{lyrics.creditUrl ? <a href={lyrics.creditUrl} target="_blank" rel="noreferrer">{lyrics.creditName}</a> : lyrics.creditName}</p>}
    </section>
  )
}
