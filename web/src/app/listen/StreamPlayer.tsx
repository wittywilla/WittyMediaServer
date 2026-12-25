// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The player for a radio station (live: nothing to seek, what it plays now beside it, tried again when it drops) and
// for a podcast episode that streams (its place kept on this device, speed, skips). One audio element, a bar or a view.
import { useEffect, useRef, useState, type CSSProperties } from 'react'
import { t } from '../../i18n'
import { IconBack15, IconClose, IconDevices, IconDown, IconExpand, IconForward30, IconMic, IconMute, IconNext, IconPause, IconPlay, IconPrev, IconRadio, IconVolume } from '../../icons'
import { Button, IconButton } from '../../ui/Button'
import { getAppChoices, getModulePlayNow } from '../api/client.generated'
import type { Http } from '../api/http'
import { clock, progressOf, SAVE_EVERY_MS } from '../player/media'
import type { PlayerView } from '../player/PlayerHost'
import { useRemote, useSteered } from '../remote/RemoteProvider'
import { takes } from '../remote/rules'
import { stateOf, steer } from '../remote/steer'
import { keepMuted, keepSpeed, keepVolume, mutedKept, speedKept, volumeKept } from '../music/prefs'
import { pressed, SPEEDS } from '../music/useEngine'
import { NOW_MS, RETRY_MS, STALL_MS, type Listened } from './model'
import { underApi, type ModuleStream } from './modulePlay'
import { serverStream } from '../../sdui/routes'
import type { ChannelLink } from '../player/cable/channel'
import '../music/music.css'

const placeKey = (at: string) => 'wms.listen.place.' + at
const placeKept = (at: string) => { try { return Number(localStorage.getItem(placeKey(at))) || 0 } catch { return 0 } }
const keepPlace = (at: string, seconds: number, duration: number) => {
  if (!at) return
  try {
    if (progressOf(seconds, duration).watched || seconds < 5) localStorage.removeItem(placeKey(at))
    else localStorage.setItem(placeKey(at), String(Math.round(seconds)))
  } catch { /* a private window */ }
}

type Now = { title?: string; subtitle?: string; picture?: string; artist?: string; track?: string }

/** A module's play (ModulePlayer): where its address is now, who hears how far it is, and its queue. */
export type ModuleSession = {
  /** Whether someone pressed something to get here; not after the page was loaded again. */
  pressed: boolean
  stream: ModuleStream
  address: () => string
  report: (position: number, paused: boolean, watched?: boolean) => void
  /** Where it is, as it goes: nothing is sent for it. */
  at: (position: number) => void
  previous?: () => void
  next?: () => void
  /** A channel: how to change it (player/cable). */
  channel?: ChannelLink
}

export default function StreamPlayer({ http, url, what, title, view, module }: { http: Http; url: string; what: Listened; title: string | undefined; view: PlayerView; module?: ModuleSession }) {
  const remote = useRemote()
  const session = useRef(module)
  session.current = module
  const live = what.kind === 'station'
  const audio = useRef<HTMLAudioElement | null>(null)
  const [paused, setPaused] = useState(true)
  const [waiting, setWaiting] = useState(false)
  const [gone, setGone] = useState(false)
  const [time, setTime] = useState({ now: 0, duration: 0 })
  const [now, setNow] = useState<Now | null>(null)
  const [volume, setVolume] = useState(volumeKept)
  const [muted, setMuted] = useState(mutedKept)
  const [speed, setSpeed] = useState(() => (live ? 1 : speedKept('podcast')))
  const [maxSpeed, setMaxSpeed] = useState(1)
  const [sleep, setSleep] = useState<{ minutes: number; until: number } | null>(null)
  // Whether it is meant to be sounding: what a dropped station is brought back for.
  const wanted = useRef(false)
  const tries = useRef(0)
  const timers = useRef({ stall: 0, retry: 0 })
  const hls = useRef<{ destroy: () => void } | null>(null)
  const asHls = useRef(false)
  const saved = useRef(0)
  const calm = () => { window.clearTimeout(timers.current.stall); window.clearTimeout(timers.current.retry); timers.current = { stall: 0, retry: 0 } }

  const drop = () => {
    hls.current?.destroy(); hls.current = null
    const el = audio.current
    if (el?.getAttribute('src')) { el.removeAttribute('src'); el.load(); setPaused(true) }
  }
  const failedOnce = () => {
    calm()
    if (!wanted.current) return
    const wait = RETRY_MS[tries.current]
    if (wait === undefined) { wanted.current = false; drop(); setGone(true); setWaiting(false); return }
    tries.current++
    setWaiting(true)
    timers.current.retry = window.setTimeout(() => void start(), wait)
  }
  const watch = () => { if (!timers.current.stall && wanted.current) timers.current.stall = window.setTimeout(() => { timers.current.stall = 0; failedOnce() }, STALL_MS) }
  const start = async () => {
    const el = audio.current
    if (!el) return
    calm(); drop()
    wanted.current = true
    setGone(false); setWaiting(true)
    watch()
    if (asHls.current && !el.canPlayType('application/vnd.apple.mpegurl')) {
      const { default: Hls } = await import('hls.js')
      if (!wanted.current || audio.current !== el) return
      const h = new Hls()
      h.loadSource(session.current?.address() ?? url); h.attachMedia(el)
      h.on(Hls.Events.ERROR, (_e, data) => { if (data.fatal) failedOnce() })
      hls.current = h
    } else {
      el.src = session.current?.address() ?? url
      if (!live) { const from = session.current ? session.current.stream.at : placeKept(what.place); el.addEventListener('loadedmetadata', () => { if (from) el.currentTime = from }, { once: true }) }
    }
    el.playbackRate = el.defaultPlaybackRate = live ? 1 : Math.min(speed, maxSpeed)
    void el.play().catch((e: unknown) => {
      // The browser wants a press first: left stopped, with the play button.
      if (e instanceof DOMException && e.name === 'NotAllowedError') { wanted.current = false; calm(); setWaiting(false) }
    })
  }
  const stop = () => {
    wanted.current = false; calm()
    setWaiting(false)
    audio.current?.pause()
    // A station is let go: it starts again at what is on air, not where it was.
    if (live) drop()
  }
  const toggle = () => {
    const el = audio.current
    if (!el) return
    if (!el.paused || (live && wanted.current)) { stop(); return }
    tries.current = 0
    if (!live && el.getAttribute('src')) { wanted.current = true; void el.play().catch(() => {}) } else void start()
  }

  useEffect(() => {
    // Sound starts only from a press: a module's may be from before the server answered, or for the one before in its queue.
    if (module ? module.pressed : pressed()) void start()
    const el = audio.current
    return () => {
      wanted.current = false; calm()
      if (el && !live && el.currentTime > 0) keepPlace(what.kind === 'episode' ? what.place : '', el.currentTime, el.duration)
      hls.current?.destroy(); hls.current = null
      if (el) { el.pause(); el.removeAttribute('src'); el.load() }
    }
  }, [url]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { const el = audio.current; if (el) { el.volume = volume; el.muted = muted } }, [volume, muted])
  useEffect(() => { if (!live) getAppChoices(http).then((c) => setMaxSpeed(Math.max(1, c.maxSpeedPercent / 100)), () => {}) }, [http, live])
  useEffect(() => { const el = audio.current; if (el && !live) el.playbackRate = el.defaultPlaybackRate = Math.min(speed, maxSpeed) }, [speed, maxSpeed, live])
  const sessionNow = module ? underApi(module.stream.nowPlaying) : ''
  const nowPath = module ? sessionNow : what.kind === 'station' ? what.now : ''
  // How far a module's play is: every 10 seconds, and when it is paused or goes on.
  const tell = (watched?: boolean) => { const el = audio.current; if (el) session.current?.report(live ? 0 : el.currentTime, el.paused, watched) }
  useEffect(() => {
    if (!module) return
    const id = window.setInterval(() => tell(), 10_000)
    // A tab closed or put away keeps the place it was at.
    const away = () => { if (document.hidden) tell() }
    document.addEventListener('visibilitychange', away)
    return () => { window.clearInterval(id); document.removeEventListener('visibilitychange', away) }
  }, [module?.stream.session]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (!nowPath || paused) return
    let on = true
    // A module's play says only what changed, and nothing at all when nothing did.
    const ask = () => {
      if (document.hidden) return
      const id = session.current?.stream.session
      const got: Promise<Now | null> = id ? getModulePlayNow(http, id).then((r) => (r.status === 204 ? null : r.json())) : http.json<Now>('GET', nowPath)
      got.then((n) => { if (on && n) setNow((was) => (id ? { ...was, ...n } : n)) }, () => {})
    }
    ask()
    const id = window.setInterval(ask, NOW_MS)
    document.addEventListener('visibilitychange', ask)
    return () => { on = false; window.clearInterval(id); document.removeEventListener('visibilitychange', ask) }
  }, [http, nowPath, paused])

  useEffect(() => {
    if (!sleep) return
    const id = window.setTimeout(() => { stop(); setSleep(null) }, Math.max(0, sleep.until - Date.now()))
    return () => window.clearTimeout(id)
  }, [sleep]) // eslint-disable-line react-hooks/exhaustive-deps

  const name = (module && now?.title) || title || (live ? t('Radio') : t('Episode'))
  const line = module ? now?.subtitle ?? module.stream.subtitle ?? '' : !live ? '' : now?.track ? `${now.artist} · ${now.track}` : now?.title ?? ''
  const item = module?.stream.item
  const playing = live ? !paused || waiting : !paused
  // The picture it came with, or the one of what is on now: this server's own addresses only.
  const [lost, setLost] = useState('')
  const found = serverStream(now?.picture ?? module?.stream.picture ?? '') ?? ''
  const picture = found === lost ? '' : found
  const art = picture ? <img className="mu-art" src={picture} alt="" onError={() => setLost(picture)} />
    : <span className="mu-art mu-noart mu-sign" aria-hidden="true">{live ? <IconRadio /> : <IconMic />}</span>
  const seek = (to: number) => { const el = audio.current; if (el && el.readyState > 0) el.currentTime = Math.max(0, Math.min(el.duration || to, to)) }

  // Another device's remote. A station is started and let go as its own button does, so what it plays is what is on air.
  useSteered({
    kind: live ? 'radio' : 'audio', item: item ?? '',
    state: () => ({ ...stateOf(audio.current, live ? 0 : time.duration, waiting), ...(live && waiting ? { status: 'buffering' as const } : {}) }),
    takes: (c) => (c.type === 'next' ? !!module?.next : c.type === 'previous' ? !!module?.previous : takes(live ? 'radio' : 'audio', c.type)),
    command: (c) => {
      const el = audio.current
      if (c.type === 'stop') view.close()
      else if (c.type === 'next') module?.next?.()
      else if (c.type === 'previous') module?.previous?.()
      else if (c.type === 'resume') { if (!playing) toggle() }
      else if (c.type === 'pause') { if (playing) stop() }
      else if (c.type === 'volume') { const v = Math.min(1, Math.max(0, c.level ?? volume)); setVolume(v); keepVolume(v); if (v > 0) { setMuted(false); keepMuted(false) } }
      else if (c.type === 'mute') { const off = c.muted ?? !muted; setMuted(off); keepMuted(off) }
      else if (el && c.type === 'rate') { steer(el, c, time.duration); setSpeed(Math.min(el.playbackRate, maxSpeed)) }
      else if (el) steer(el, c, time.duration)
    },
  }, () => audio.current, [paused, waiting, volume, muted])

  const actions = useRef({ toggle, stop, seek })
  actions.current = { toggle, stop, seek }
  useEffect(() => {
    const session = navigator.mediaSession
    if (!session) return
    const handlers: [MediaSessionAction, MediaSessionActionHandler][] = [
      ['play', () => actions.current.toggle()], ['pause', () => actions.current.stop()], ['stop', () => actions.current.stop()],
      ...(live ? [] : [
        ['seekbackward', (d: MediaSessionActionDetails) => actions.current.seek((audio.current?.currentTime ?? 0) - (d.seekOffset ?? 10))],
        ['seekforward', (d: MediaSessionActionDetails) => actions.current.seek((audio.current?.currentTime ?? 0) + (d.seekOffset ?? 30))],
        ['seekto', (d: MediaSessionActionDetails) => { if (d.seekTime !== undefined) actions.current.seek(d.seekTime) }],
      ] as [MediaSessionAction, MediaSessionActionHandler][]),
    ]
    const set = (a: MediaSessionAction, h: MediaSessionActionHandler | null) => { try { session.setActionHandler(a, h) } catch { /* not one this browser has */ } }
    handlers.forEach(([a, h]) => set(a, h))
    return () => { handlers.forEach(([a]) => set(a, null)); session.metadata = null; session.playbackState = 'none' }
  }, [live])
  useEffect(() => {
    if (!navigator.mediaSession || typeof MediaMetadata === 'undefined') return
    navigator.mediaSession.metadata = new MediaMetadata({ title: line || name, artist: line ? name : '' })
  }, [line, name])
  useEffect(() => { if (navigator.mediaSession) navigator.mediaSession.playbackState = paused ? 'paused' : 'playing' }, [paused])

  const events = {
    onPlay: () => { setPaused(false); tell() },
    onPause: () => { setPaused(true); tell(); const el = audio.current; if (el && what.kind === 'episode' && el.currentTime > 0) keepPlace(what.place, el.currentTime, el.duration) },
    onPlaying: () => { tries.current = 0; calm(); setWaiting(false) },
    onWaiting: () => { setWaiting(true); if (live) watch() },
    onStalled: () => { if (live) watch() },
    onTimeUpdate: () => {
      const el = audio.current
      if (!el) return
      window.clearTimeout(timers.current.stall); timers.current.stall = 0
      setTime({ now: el.currentTime, duration: Number.isFinite(el.duration) ? el.duration : 0 })
      if (!el.ended) session.current?.at(el.currentTime)
      if (what.kind === 'episode' && Date.now() - saved.current >= SAVE_EVERY_MS) { saved.current = Date.now(); keepPlace(what.place, el.currentTime, el.duration) }
    },
    // A station has no end: one is a drop.
    onEnded: () => { if (live) failedOnce(); else if (session.current) { wanted.current = false; tell(true); session.current.next?.() } else { wanted.current = false; if (what.kind === 'episode') keepPlace(what.place, time.duration, time.duration) } },
    onError: () => {
      const el = audio.current
      // hls.js says its own errors.
      if (hls.current || !el?.getAttribute('src')) return
      // A station that sends a playlist where the browser can't read one: hls.js does.
      if (!asHls.current && el?.error?.code === MediaError.MEDIA_ERR_SRC_NOT_SUPPORTED) { asHls.current = true; void start(); return }
      failedOnce()
    },
  }

  const percent = Math.round((muted ? 0 : volume) * 100)
  const play = (
    <IconButton label={playing ? t('Pause') : t('Play')} hideTip variant="primary" round className="mu-play" onClick={toggle}>
      {playing ? <IconPause /> : <IconPlay />}
    </IconButton>
  )
  const previous = module?.previous && <IconButton label={t('Previous')} hideTip onClick={module.previous}><IconPrev /></IconButton>
  const next = module?.next && <IconButton label={t('Next')} hideTip onClick={module.next}><IconNext /></IconButton>
  const status = gone ? <p className="error" role="alert">{live ? t('The station isn’t answering.') : t('This couldn’t be played. Open it again from its page.')}</p>
    : waiting ? <p className="mu-sub" role="status">{tries.current ? t('Trying again…') : t('Connecting…')}</p> : null
  const back = !live && <IconButton label={t('Back {n} seconds', { n: 15 })} className="mu-bar-x" onClick={() => seek(time.now - 15)}><IconBack15 /></IconButton>
  const ahead = !live && <IconButton label={t('Forward {n} seconds', { n: 30 })} className="mu-bar-x" onClick={() => seek(time.now + 30)}><IconForward30 /></IconButton>
  const sound = (
    <div className="mu-volume">
      <IconButton label={muted ? t('Unmute') : t('Mute')} hideTip aria-pressed={muted} onClick={() => { keepMuted(!muted); setMuted(!muted) }}>{muted ? <IconMute /> : <IconVolume />}</IconButton>
      <input type="range" min={0} max={100} step={2} value={percent} aria-label={t('Volume')} aria-valuetext={t('{n}%', { n: percent })}
        style={{ '--done': percent + '%' } as CSSProperties}
        onChange={(e) => { const v = Number(e.target.value) / 100; setVolume(v); keepVolume(v); if (v > 0) { setMuted(false); keepMuted(false) } }} />
    </div>
  )
  const element = <audio ref={audio} preload="none" crossOrigin="use-credentials" {...events} />

  return (
    <div className={view.docked ? 'mu mu-bar' : 'mu mu-full mu-listen' + (picture ? ' mu-washed' : '')} role={view.docked ? undefined : 'dialog'} aria-modal={view.docked ? undefined : true} aria-label={view.docked ? undefined : t('Now playing')}
      onKeyDown={(e) => { if (!view.docked && e.key === 'Escape' && !e.defaultPrevented) { e.preventDefault(); view.dock() } }}>
      {element}
      {view.docked ? (
        <div className="mu-bar-in">
          <button type="button" className="mu-bar-what" onClick={view.expand} aria-label={t('Open Now playing: {title}', { title: name })}>
            {art}
            <span className="mu-words"><bdi className="mu-title">{name}</bdi>{line && <bdi className="mu-sub">{line}</bdi>}</span>
          </button>
          <div className="mu-bar-mid"><div className="mu-transport" dir="ltr">{previous}{back}{play}{ahead}{next}</div>{status}</div>
          <div className="mu-bar-end">
            {sound}
            <IconButton label={t('Open Now playing')} hideTip onClick={view.expand}><IconExpand /></IconButton>
            <IconButton label={t('Stop and close the player')} hideTip onClick={view.close}><IconClose /></IconButton>
          </div>
        </div>
      ) : (
        <>
          {picture && <div className="mu-wash" aria-hidden="true"><img src={picture} alt="" /></div>}
          <header className="mu-top">
            <IconButton label={t('Back')} className="mu-out" hideTip autoFocus onClick={view.dock}><IconDown /></IconButton>
            {sound}
            <IconButton label={t('Stop and close the player')} hideTip onClick={view.close}><IconClose /></IconButton>
          </header>
          <div className="mu-main">
            <div className="mu-cover"><div className="mu-cover-in">{art}</div></div>
            <div className="mu-under">
              {live && <p className="mu-live">{t('Live radio')}</p>}
              <h1><bdi>{name}</bdi></h1>
              {line && <p className="mu-sub" aria-live="polite"><bdi>{line}</bdi></p>}
              {status}
              <div className="mu-controls">
                {!live && <div className="mu-seek">
                  <input type="range" min={0} max={Math.max(1, Math.round(time.duration))} step={5} value={Math.round(time.now)} disabled={!time.duration}
                    style={{ '--done': (time.duration ? (time.now / time.duration) * 100 : 0) + '%' } as CSSProperties}
                    aria-label={t('Seek')} aria-valuetext={t('{now} of {total}', { now: clock(time.now), total: clock(time.duration) })} onChange={(e) => seek(Number(e.target.value))} />
                  <span className="mu-num">{clock(time.now)}</span>
                  <span className="mu-num">{clock(time.duration)}</span>
                </div>}
                <div className="mu-transport" dir="ltr">{previous}{back}{play}{ahead}{next}</div>
              </div>
              <div className="mu-row">
                {!live && <label className="mu-pick"><span>{t('Speed')}</span>
                  <select className="input" value={speed} onChange={(e) => { const v = Number(e.target.value); setSpeed(v); keepSpeed('podcast', v) }}>
                    {SPEEDS.filter((x) => x <= 1 || x <= maxSpeed).map((x) => <option key={x} value={x}>{x === 1 ? t('Normal') : x + '×'}</option>)}
                  </select></label>}
                <label className="mu-pick"><span>{t('Sleep timer')}</span>
                  <select className="input" value={sleep?.minutes ?? 0} onChange={(e) => { const m = Number(e.target.value); setSleep(m ? { minutes: m, until: Date.now() + m * 60_000 } : null) }}>
                    <option value={0}>{t('Off')}</option>
                    {[15, 30, 45, 60, 90].map((n) => <option key={n} value={n}>{t('{n} minutes', { n })}</option>)}
                  </select></label>
                {!live && <Button size="sm" variant="ghost" onClick={() => seek(0)}>{t('Start again')}</Button>}
                {item && remote.allowed && <Button size="sm" variant="ghost" onClick={() => remote.open({ item, title: name, kind: 'audio' })}><IconDevices /> {t('Play on…')}</Button>}
              </div>
              {sleep && <p className="mu-sub" role="status">{t('Playback stops at {time}', { time: new Date(sleep.until).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' }) })}</p>}
            </div>
          </div>
        </>
      )}
    </div>
  )
}
