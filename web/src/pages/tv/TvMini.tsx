// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { IconDown, IconPause, IconPlay, IconUp } from '../../icons'
import { useIdle } from '../../player/hooks'
import MiniBar from '../../player/MiniBar'
import { setDockTv, type DockTv } from '../../player/dock'
import { leaveMini, liveVideo, useLive } from './live'
import { catchupKey } from './guideLogic'
import { rememberChannel } from './look'
import { nextChannel, programmeShare } from './miniLogic'
import { fmtClock, getLineup, type GuideChannel } from './tvApi'
import { t, tx } from '../../i18n'
import { setCorner, useCornerPlace } from '../../sdui/frame/corner'

// A WittyTV channel in the app's mini player: the player dock (PlayerDock) shows this in its
// corner once the viewer leaves the watch view, or sends a channel here from the guide's preview.
// The picture is the TV section's one player (live.ts), moved here without tuning again; the bar
// is the one films and episodes have (MiniBar). The line is the programme on now, as a live
// channel has nowhere to seek to. Full player goes back to the channel; Stop leaves it at once.
export default function TvMini({ tv }: { tv: DockTv }) {
  const nav = useNavigate()
  const params = new URLSearchParams(tv.search)
  const cuStart = Number(params.get('from')) || 0, cuEnd = Number(params.get('to')) || 0
  const fromStart = cuStart > 0 && cuEnd > cuStart
  const liveKey = fromStart ? catchupKey(tv.key, cuStart, cuEnd) : tv.key
  const stage = useRef<HTMLDivElement | null>(null)
  const root = useIdle(3000, [])
  const live = useLive(liveKey, stage, true)
  const mine = live.key === liveKey
  const info = mine ? live.info : null
  const [ch, setCh] = useState<GuideChannel | null>(null)
  const [paused, setPaused] = useState(false)
  const [now, setNow] = useState(() => Date.now() / 1000)
  useEffect(() => { const i = setInterval(() => setNow(Date.now() / 1000), 15000); return () => clearInterval(i) }, [])

  // The number and name straight away, from the list, while the server answers.
  useEffect(() => {
    let on = true
    getLineup().then((l) => { if (on) setCh(l.find((c) => c.key === tv.key) || null) }).catch(() => {})
    return () => { on = false }
  }, [tv.key])

  // Watched with sound, as the watch view is, whatever the guide's preview had; and playing, unless the
  // viewer paused it. A browser that won't start it with sound starts it silent.
  useLayoutEffect(() => {
    const v = liveVideo()
    v.muted = false
    v.removeAttribute('aria-hidden')
    v.removeAttribute('tabindex')
  }, [])
  useEffect(() => {
    if (!mine || !live.ready) return
    const v = liveVideo()
    if (v.paused && !live.away) v.play().catch(() => { v.muted = true; v.play().catch(() => {}) })
  }, [mine, live.ready]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    const v = liveVideo()
    const on = () => setPaused(v.paused)
    on()
    v.addEventListener('play', on)
    v.addEventListener('pause', on)
    return () => { v.removeEventListener('play', on); v.removeEventListener('pause', on) }
  }, [])

  const number = info?.number ?? ch?.number ?? ''
  const name = info?.name ?? ch?.name ?? ''
  const p = info?.now
  const share = fromStart ? null : programmeShare(p, now)
  const expand = () => nav(`/tv/watch/${tv.key}${tv.search}`)
  const close = () => { setDockTv(null); leaveMini() }
  const step = async (dir: 1 | -1) => {
    const list = await getLineup().catch(() => [] as GuideChannel[])
    const next = nextChannel(list, tv.key, dir)
    if (!next) return
    rememberChannel(next.key)
    setDockTv({ key: next.key, search: '' })
  }
  const toggle = () => {
    const v = liveVideo()
    if (v.paused) v.play().catch(() => {})
    else v.pause()
  }
  const label = number || name ? t('Channel {number}, {name}', { number, name }) : t('Live TV')
  useEffect(() => { liveVideo().setAttribute('aria-label', label) }, [label])
  // The app's frame holds it in its corner (FrameState.corner): the frame draws its name with Expand and Close and
  // says where the picture goes; the picture keeps its own buttons (pause, channels) over it. Until the frame is
  // drawn, the mini player places itself and has Expand and Close of its own.
  const stopRef = useRef(close)
  stopRef.current = close
  const to = `/tv/watch/${tv.key}${tv.search}`
  useEffect(() => { setCorner({ label, to, stop: () => stopRef.current() }) }, [label, to])
  useEffect(() => () => setCorner(null), [])
  const place = useCornerPlace()
  const framed = place ? { inset: 'auto', left: place.view.x, top: place.view.y, width: place.view.w, height: place.view.h, aspectRatio: 'auto' } : undefined

  return (
    <div className={'player mini tv-mini' + (place ? ' in-frame' : '')} ref={root} tabIndex={-1} role="region" aria-label={t('Mini player: {what}', { what: label })}
      onDoubleClick={expand} style={framed}>
      <div className="stage" ref={stage} />
      {!(mine && live.playing) && !(mine && live.err) && <div className="center-spinner"><div className="spinner" /></div>}
      {mine && live.err && <div className="overlay-msg" role="alert"><div className="box">{tx(live.err)}</div></div>}
      <MiniBar onExpand={expand} onClose={close} framed={!!place}
        line={share != null && p ? { label: t('Programme'), max: p.end - p.start, now: share * (p.end - p.start), text: t('{start} to {end}', { start: fmtClock(p.start), end: fmtClock(p.end) }) } : null}
        title={<>{number && <b className="tv-mini-num">{number}</b>} {name || t('Tuning…')}</>}
        sub={<><span className="tv-mini-live">{fromStart ? t('From the start') : t('Live')}</span>{p?.title ? ' · ' + p.title : ''}</>}>
        {!fromStart && <button className="ibtn" onClick={() => void step(-1)} title={t('Channel down')} aria-label={t('Channel down')}><IconDown /></button>}
        <button className="ibtn big" onClick={toggle} title={paused ? t('Play') : t('Pause')} aria-label={paused ? t('Play') : t('Pause')}>{paused ? <IconPlay /> : <IconPause />}</button>
        {!fromStart && <button className="ibtn" onClick={() => void step(1)} title={t('Channel up')} aria-label={t('Channel up')}><IconUp /></button>}
      </MiniBar>
    </div>
  )
}
