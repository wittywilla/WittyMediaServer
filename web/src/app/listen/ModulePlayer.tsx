// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A module's station or episode in the app's own player: asked for by the module's key or an item
// (openModulePlay), gone on through its queue, its place told to the server and its addresses renewed. Sound is
// StreamPlayer's, a picture the video player's (MediaPlayer), each with this session.
import { lazy, Suspense, useCallback, useEffect, useRef, useState } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { toast } from '../../ui/Toast'
import { Spinner } from '../ui/parts'
import { nextModulePlay, openModulePlay, previousModulePlay, renewModulePlay, saveModulePlayProgress, stopPlayback } from '../api/client.generated'
import type { Http } from '../api/http'
import type { PlayerView } from '../player/PlayerHost'
import { why } from '../words'
import { channelOf } from '../player/cable/channel'
import { leave } from '../player/cable/data'
import { moduleStream, type ModuleStream } from './modulePlay'
import { pressed } from '../music/useEngine'
import StreamPlayer from './StreamPlayer'
import '../music/music.css'

const MediaPlayer = lazy(() => import('../player/MediaPlayer'))

export default function ModulePlayer({ http, module, what, view }: { http: Http; module: string; what: { key?: string; item?: string }; view: PlayerView }) {
  const [now, setNow] = useState<{ stream: ModuleStream; count: number } | null>(null)
  const [failed, setFailed] = useState('')
  const address = useRef('')
  const session = useRef('')
  // Where it is by now, for when it is closed or gone on from between two reports.
  const place = useRef<number | null>(null)
  const asked = useRef(pressed())
  // A channel is changed here, under the same player, so full screen and the banner stay. `play` is what plays now:
  // the page's own key, or the channel changed to.
  const [play, setPlay] = useState(what)
  const [turn, setTurn] = useState(0)
  const [tuning, setTuning] = useState(false)
  useEffect(() => { setPlay(what) }, [what.key, what.item]) // eslint-disable-line react-hooks/exhaustive-deps
  const channel = channelOf(module, play.key)

  const take = useCallback((next: { stream: ModuleStream; count: number }) => {
    session.current = next.stream.session
    place.current = null
    address.current = next.stream.url
    setNow(next)
  }, [])

  useEffect(() => {
    let gone = false
    setFailed(''); setTuning(true)
    openModulePlay(http, { module, ...play }).then((r) => r.json()).then((answer) => {
      const next = moduleStream(answer)
      if (gone) { if (next) void stopPlayback(http, next.stream.session).catch(() => {}); return }
      setTuning(false)
      if (next) take(next)
      else setFailed(t('This couldn’t be played. Open it again from its page.'))
    }, (e) => { if (!gone) { setTuning(false); setFailed(why(e)) } })
    return () => {
      gone = true
      const id = session.current
      if (!id) return
      session.current = ''
      const stop = () => { void stopPlayback(http, id).catch(() => {}) }
      const was = channelOf(module, play.key)
      // The channel's stream is let go first, so its tuner is free for the next one.
      if (was) void leave(http, module, was.channel, id).catch(() => {}).finally(stop)
      else if (place.current === null) stop()
      else saveModulePlayProgress(http, id, { position: place.current, paused: true }).then(stop, stop)
    }
  }, [http, module, play.key, play.item, turn]) // eslint-disable-line react-hooks/exhaustive-deps

  // Fresh addresses a minute before these run out. What is being read isn't cut: they are for the next try.
  const [round, setRound] = useState(0)
  const playing = now?.stream
  useEffect(() => {
    if (!playing?.renew || !playing.ttl) return
    const id = window.setTimeout(() => {
      renewModulePlay(http, playing.session).then((r) => r.json()).then((s: { url?: string }) => {
        const next = moduleStream({ type: 'play', url: s.url, params: s })
        if (next) address.current = next.stream.url
        setRound((n) => n + 1)
      }, () => {})
    }, Math.max(30, playing.ttl - 60) * 1000)
    return () => window.clearTimeout(id)
  }, [http, playing, round])

  const step = async (forward: boolean) => {
    asked.current = true
    try {
      if (place.current !== null) await saveModulePlayProgress(http, session.current, { position: place.current, paused: true }).catch(() => {})
      const r = await (forward ? nextModulePlay : previousModulePlay)(http, session.current)
      if (r.status === 204) return
      const next = moduleStream(await r.json())
      if (next) take({ stream: next.stream, count: now?.count ?? 1 })
    } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const report = (position: number, paused: boolean, watched?: boolean) => {
    if (!session.current) return
    // Heard to its end: nothing is left to say when it is closed.
    if (watched) place.current = null
    saveModulePlayProgress(http, session.current, { position: Math.max(0, position), paused, ...(watched ? { watched } : {}) }).catch((e: { status?: number }) => {
      // Over, or screen time is up: the player stops.
      if (e.status === 403) { toast(why(e), { tone: 'warn' }); view.close() }
    })
  }

  const tune = (key: string) => { asked.current = true; if (key === play.key) setTurn((n) => n + 1); else setPlay({ key }) }
  if (!now) {
    return (
      <div className={view.docked ? 'mu mu-bar' : 'mu mu-full'}>
        <div className="mu-main">
          {failed ? <p className="error" role="alert">{failed}</p> : <p className="mu-sub" role="status">{t('Connecting…')}</p>}
          {failed && channel && <Button onClick={() => setTurn((n) => n + 1)}>{t('Try again')}</Button>}
          <Button autoFocus onClick={view.close}>{t('Close')}</Button>
        </div>
      </div>
    )
  }
  const s = now.stream
  const many = now.count > 1
  const link = channel ? { module, channel: channel.channel, past: channel.past, tune, tuning, failed, retry: () => setTurn((n) => n + 1) } : undefined
  const mine = { channel: link, pressed: asked.current, stream: s, address: () => address.current, report, at: (seconds: number) => { if (!s.live) place.current = seconds }, ...(many || s.previous ? { previous: () => void step(false) } : {}), ...(many || s.next ? { next: () => void step(true) } : {}) }
  if (s.kind === 'video') {
    return (
      <Suspense fallback={view.docked ? null : <Spinner />}>
        <MediaPlayer key={link ? 'channel' : s.url} http={http} source={{ stream: s.url, title: s.title, muted: s.muted }} view={view} module={mine} />
      </Suspense>
    )
  }
  return (
    <StreamPlayer key={s.url} http={http} url={s.url} title={s.title} view={view}
      what={s.live ? { kind: 'station', now: '' } : { kind: 'episode', place: '' }} module={mine} />
  )
}
