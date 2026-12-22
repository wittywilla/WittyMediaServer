// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Karaoke for one song: its separated parts, played in time with the song (which is silent meanwhile), how loud the
// singer stays, and the words large. The server makes the parts; while it does, how far it is shows here.
import { useEffect, useRef, useState, type CSSProperties, type RefObject } from 'react'
import { t, tx } from '../../i18n'
import { IconClose } from '../../icons'
import { IconButton } from '../../ui/Button'
import { getLyrics, playStemPath, prepareKaraoke, getKaraoke, type KaraokeState, type Lyrics } from '../api/client.generated'
import { BASE, type Http } from '../api/http'
import { lineAt, unsettled } from '../player/lyrics'
import { Spinner } from '../ui/parts'
import { why } from '../words'
import { karaokeOffered, partLevel } from './model'
import { keepVocals, vocalsKept } from './prefs'

/** What the server has for a song, asked again while it is being made. Null until it says, and where it can't. */
export function useKaraoke(http: Http, itemId: string | null) {
  // Kept with the song it is about, so one song's parts are never taken for the next one's.
  const [got, setGot] = useState<{ item: string; state: KaraokeState } | null>(null)
  const state = got && got.item === itemId ? got.state : null
  const [problem, setProblem] = useState<unknown>(null)
  const [asks, setAsks] = useState(0)
  useEffect(() => { setProblem(null) }, [itemId])
  useEffect(() => {
    if (!itemId) return
    let on = true, timer = 0
    const ask = async () => {
      try {
        const now = await getKaraoke(http, itemId)
        if (!on) return
        setGot({ item: itemId, state: now })
        if (now.pollSeconds > 0) timer = window.setTimeout(ask, now.pollSeconds * 1000)
      } catch { /* no karaoke to offer */ }
    }
    void ask()
    return () => { on = false; window.clearTimeout(timer) }
  }, [http, itemId, asks])
  const prepare = async () => {
    if (!itemId) return
    setProblem(null)
    try { setGot({ item: itemId, state: await prepareKaraoke(http, itemId, { quick: true }) }); setAsks((n) => n + 1) } catch (e) { setProblem(e) }
  }
  return { state: karaokeOffered(state) ? state : null, problem, prepare }
}

export type KaraokeHook = ReturnType<typeof useKaraoke>

type Props = {
  http: Http; itemId: string; karaoke: KaraokeHook; media: RefObject<HTMLAudioElement | null>
  volume: number; muted: boolean; hidden: boolean
  /** Whether the parts are what is heard, so the song itself is silenced. */
  onSounding: (on: boolean) => void
  close: () => void
}

export function Karaoke({ http, itemId, karaoke, media, volume, muted, hidden, onSounding, close }: Props) {
  const k = karaoke.state
  const [vocals, setVocals] = useState(vocalsKept)
  const [broken, setBroken] = useState(false)
  const stems = useRef(new Map<string, HTMLAudioElement>())
  const ready = k?.state === 'ready' && !!k.stems.length && !broken
  useEffect(() => { onSounding(ready); return () => onSounding(false) }, [ready, onSounding])

  useEffect(() => {
    if (!ready || !k) return
    for (const part of k.stems) {
      const el = stems.current.get(part.name)
      if (el) { el.volume = volume * partLevel(k.mix, part.role, vocals); el.muted = muted }
    }
  }, [ready, k, volume, muted, vocals])

  useEffect(() => {
    const m = media.current
    if (!ready || !m) return
    // The song is the clock: a part a little out is played a little faster or slower, one far out is moved.
    const follow = () => {
      for (const el of stems.current.values()) {
        if (m.paused || m.ended) { if (!el.paused) el.pause() } else if (el.paused) void el.play().catch(() => {})
        const out = el.currentTime - m.currentTime
        if (Math.abs(out) > 0.4 || (m.paused && Math.abs(out) > 0.05)) el.currentTime = m.currentTime
        const rate = m.playbackRate * (m.paused || Math.abs(out) <= 0.04 || Math.abs(out) > 0.4 ? 1 : out > 0 ? 0.97 : 1.03)
        if (el.playbackRate !== rate) el.playbackRate = rate
      }
    }
    follow()
    const timer = window.setInterval(follow, 200)
    const events = ['play', 'pause', 'seeked']
    events.forEach((e) => m.addEventListener(e, follow))
    const held = [...stems.current.values()]
    return () => { window.clearInterval(timer); events.forEach((e) => m.removeEventListener(e, follow)); held.forEach((el) => el.pause()) }
  }, [ready, media, k?.version])

  const percent = Math.round(vocals * 100)
  return (
    <>
      {ready && k!.stems.map((part) => (
        <audio key={part.name + ':' + part.version} preload="auto" crossOrigin="use-credentials" src={BASE + playStemPath(itemId, part.name)}
          ref={(el) => { if (el) stems.current.set(part.name, el); else stems.current.delete(part.name) }} onError={() => setBroken(true)} />
      ))}
      {!hidden && (
        <section className="mu-panel mu-kara" aria-label={t('Karaoke')}>
          <header className="mu-panel-head">
            <h2>{t('Karaoke')}</h2>
            <IconButton label={t('Leave karaoke')} hideTip onClick={close}><IconClose /></IconButton>
          </header>
          {!!karaoke.problem && <p className="error" role="alert">{why(karaoke.problem)}</p>}
          {broken && <p className="error" role="alert">{t('This browser couldn’t play the separated parts.')}</p>}
          {!k ? <Spinner /> : k.state === 'preparing' ? (
            <p role="status">{k.progress === undefined ? t('Making the karaoke version…') : t('Making the karaoke version… {n}%', { n: k.progress })}</p>
          ) : k.state !== 'ready' ? (
            <div>
              {k.message && <p role="status">{tx(k.message)}</p>}
              <button type="button" className="btn primary" onClick={() => void karaoke.prepare()}>{t('Make the karaoke version')}</button>
            </div>
          ) : (
            <>
              <label className="mu-vocals">
                <span>{t('Vocals')}</span>
                <input type="range" min={0} max={100} step={5} value={percent} aria-valuetext={t('{n}%', { n: percent })}
                  style={{ '--done': percent + '%' } as CSSProperties}
                  onChange={(e) => { const v = Number(e.target.value) / 100; setVocals(v); keepVocals(v) }} />
                <span className="mu-num">{t('{n}%', { n: percent })}</span>
              </label>
              {k.quality === 'approximate' && <p className="mu-none">{t('A quick version: some of the singing may remain.')}</p>}
              {k.improving ? <p role="status">{k.progress === undefined ? t('A better version is being made…') : t('A better version is being made… {n}%', { n: k.progress })}</p>
                : k.canImprove && <button type="button" className="btn sm" onClick={() => void karaoke.prepare()}>{t('Make a better version')}</button>}
            </>
          )}
          <BigWords http={http} itemId={itemId} media={media} />
        </section>
      )}
    </>
  )
}

function BigWords({ http, itemId, media }: { http: Http; itemId: string; media: RefObject<HTMLAudioElement | null> }) {
  const [lyrics, setLyrics] = useState<Lyrics | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [ms, setMs] = useState(0)
  useEffect(() => {
    let on = true, timer = 0, times = 0
    const ask = async () => {
      try {
        const got = await getLyrics(http, itemId, { fetch: true })
        if (!on) return
        setLyrics(got)
        if (unsettled(got) && ++times < 20) timer = window.setTimeout(ask, 3000)
      } catch (e) { if (on) setFailed(e) }
    }
    void ask()
    return () => { on = false; window.clearTimeout(timer) }
  }, [http, itemId])
  const synced = !!lyrics?.synced && !!lyrics.lines.length
  useEffect(() => {
    if (!synced) return
    const timer = window.setInterval(() => { if (!document.hidden && media.current) setMs(Math.round(media.current.currentTime * 10) * 100) }, 100)
    return () => window.clearInterval(timer)
  }, [synced, media])

  if (failed) return <p role="alert">{why(failed)}</p>
  if (!lyrics) return <Spinner />
  if (!synced) return lyrics.plain ? <pre className="mu-big-plain" tabIndex={0} dir="auto">{lyrics.plain}</pre> : <p className="mu-none">{t('No lyrics for this song')}</p>
  const at = ms - lyrics.offsetMs
  const i = lineAt(lyrics.lines, at)
  const line = lyrics.lines[i]
  return (
    <div className="mu-big">
      <p className="mu-big-line" dir="auto">
        {!line ? '♪' : line.words.length ? line.words.map((w, n) => <span key={n} className={w.atMs <= at ? 'sung' : undefined}>{w.text}</span>) : <span className="sung">{line.text || '♪'}</span>}
      </p>
      <p className="mu-big-next" dir="auto">{lyrics.lines[i + 1]?.text ?? ''}</p>
    </div>
  )
}
