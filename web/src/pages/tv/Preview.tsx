// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { IconClose, IconFull, IconMini, IconMute, IconVolume } from '../../icons'
import { PREVIEW_SIZES, previewSizeName, setLook, type Look } from './look'
import { PREVIEW_MIN } from './tvThemes'
import { liveNow, liveVideo, useBackgroundPlay, useLive } from './live'
import { letGo } from './backgroundPlay'
import Slate from './Slate'
import { setDockTv, useDockTv } from '../../player/dock'
import { fmtClock } from './tvApi'
import { t, tx } from '../../i18n'

// The little TV on the guide. It waits for the highlight to settle before
// tuning, because each channel it shows runs a stream, and moving on leaves the
// last at once, so a channel that was only flicked past stops. With the tab in the
// background it carries on, unless this device turned off "Keep playing when this tab is in
// the background" (backgroundPlay.ts), when it stops until the tab is shown. The picture is the
// TV section's one player (live.ts): the channel that was being watched carries on here without tuning
// again, and carries on into the watch view the same way.
//
// It sits in the page's layout, not over it, so it can't cover anything. It starts at
// a size that suits the theme and the window (`start`). Someone can make it any width
// from small up to what the page can spare (`max`), by dragging its handle or with the
// keys on it, and it snaps to the named sizes. A size someone chose is theirs to keep.
//
// Its mini player button sends the channel to the app's mini player (player/dock.ts), to keep
// watching it while browsing elsewhere. While a channel plays there the picture is the mini
// player's, and this says so, with a way to have it back here.

const SETTLE_MS = 1500
const STEP = 24
const SNAP_WITHIN = 18

const snap = (w: number) => PREVIEW_SIZES.find((s) => Math.abs(s.w - w) <= SNAP_WITHIN)?.w ?? w

// `mini` is the full-screen guide's little player in the corner: a set size, and what's on under it, in a line or two.
export default function Preview({ channel, label, look, max, start, mini }: { channel: string; label: string; look: Look; max: number; start: number; mini?: boolean }) {
  const nav = useNavigate()
  const box = useRef<HTMLDivElement | null>(null)
  const screen = useRef<HTMLDivElement | null>(null)
  const [hidden, setHidden] = useState(() => document.hidden)
  const { keep } = useBackgroundPlay()
  const away = letGo(hidden, keep)
  // The channel this asks the player for: the highlighted one once it has settled, or at once
  // when it's the one already playing.
  const [want, setWant] = useState(() => (channel && channel === liveNow().key ? channel : ''))
  const live = useLive(want, screen)
  const docked = !!useDockTv()
  const mine = !!want && live.key === want && !docked
  const [shown, setShown] = useState(false)

  useEffect(() => {
    const on = () => setHidden(document.hidden)
    document.addEventListener('visibilitychange', on)
    return () => document.removeEventListener('visibilitychange', on)
  }, [])

  useEffect(() => {
    if (!channel || away) { setWant(''); return }
    if (channel === liveNow().key) { setWant(channel); return }
    setWant('')
    const t = setTimeout(() => setWant(channel), SETTLE_MS)
    return () => clearTimeout(t)
  }, [channel, away])

  useLayoutEffect(() => {
    const v = liveVideo()
    v.setAttribute('aria-hidden', 'true')
    v.tabIndex = -1
  }, [])
  // Sound only when asked for; a browser that won't start it with sound starts it silent.
  useEffect(() => {
    setShown(false)
    if (!mine || !live.ready) return
    const v = liveVideo()
    v.muted = !look.previewSound
    let on = true
    v.play().then(() => { if (on) setShown(true) })
      .catch(() => { v.muted = true; v.play().then(() => { if (on) setShown(true) }).catch(() => {}) })
    return () => { on = false }
  }, [mine, live.ready]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { if (mine) liveVideo().muted = !look.previewSound }, [mine, look.previewSound])
  const failed = mine && !!live.err
  const state = docked ? 'docked' : !channel || away ? 'idle' : failed ? 'failed' : mine && shown && live.playing ? 'playing' : 'tuning'
  const msg = failed ? live.err : ''
  const info = mine ? live.info : null

  // Below what the controls need, a preview can't be used at all.
  const least = Math.min(PREVIEW_MIN, max)
  const width = mini ? start : Math.max(least, Math.min(max, look.previewW ?? start))
  const setWidth = (w: number) => setLook({ previewW: Math.round(Math.max(least, Math.min(max, w))) })

  // Dragging changes only this element, so nothing else redraws on every move.
  const onDrag = (e: React.PointerEvent) => {
    const el = box.current
    if (!el) return
    e.preventDefault()
    const startX = e.clientX, startW = el.getBoundingClientRect().width
    const sign = look.previewSide === 'right' ? -1 : 1
    let now = startW
    const move = (ev: PointerEvent) => {
      now = snap(Math.max(least, Math.min(max, startW + (ev.clientX - startX) * sign)))
      el.style.width = now + 'px'
    }
    const up = () => {
      window.removeEventListener('pointermove', move)
      window.removeEventListener('pointerup', up)
      window.removeEventListener('pointercancel', up)
      setWidth(now)
    }
    window.addEventListener('pointermove', move)
    window.addEventListener('pointerup', up)
    window.addEventListener('pointercancel', up)
  }
  // The named sizes that fit, for jumping between with Page keys and the buttons.
  const sizes = PREVIEW_SIZES.map((s) => s.w).filter((w) => w <= max)
  const up = () => { const n = sizes.find((w) => w > width + 1); setWidth(n ?? max) }
  const down = () => { const n = [...sizes].reverse().find((w) => w < width - 1); setWidth(n ?? least) }
  const onKey = (e: React.KeyboardEvent) => {
    switch (e.key) {
      case 'ArrowRight': setWidth(width + STEP); break
      case 'ArrowLeft': setWidth(width - STEP); break
      case 'PageUp': up(); break
      case 'PageDown': down(); break
      case 'Home': setWidth(least); break
      case 'End': setWidth(max); break
      default: return
    }
    e.preventDefault(); e.stopPropagation()
  }
  return (
    <div className={'ctv-preview side-' + look.previewSide + (mini ? ' mini' : '')} ref={box} style={{ width }} role="group" aria-label={t('Preview: {channel}', { channel: label || t('no channel') })}>
      <div className="ctv-preview-screen">
        <div className="ctv-preview-slot" ref={screen} />
        {state === 'playing' && info?.now?.kind === 'slate' && <Slate name={info.name} next={info.next} />}
        {state !== 'playing' && (
          <div className="ctv-preview-msg" aria-live="polite">
            {/* Only a failure is said aloud: moving through the guide already says each channel, and "Tuning…" on every move is noise. */}
            {state === 'docked' ? <><small>{t('Playing in the mini player')}</small> <button type="button" className="ctv-btn sm" onClick={() => setDockTv(null)}>{t('Watch it here')}</button></> : state === 'failed' ? <small>{msg.length > 90 ? t('Not available') : tx(msg) || t('Not available')}</small> : state === 'tuning' ? <small aria-hidden="true">{info ? t('Tuning…') : label}</small> : <small aria-hidden="true">{hidden ? t('Paused while this page is in the background') : t('No preview for this channel')}</small>}
          </div>
        )}
        {!mini && <span className="ctv-preview-handle" role="slider" tabIndex={0} aria-label={t('Preview size')} aria-orientation="horizontal"
          aria-valuemin={Math.round(least)} aria-valuemax={Math.round(max)} aria-valuenow={Math.round(width)} aria-valuetext={previewSizeName(width)}
          title={t('Drag to resize, or use the arrow keys')} onPointerDown={onDrag} onKeyDown={onKey} />}
      </div>
      <div className="ctv-preview-bar">
        <span className="ctv-preview-name">{label}</span>
        {!mini && <button type="button" className="ctv-preview-size" onClick={down} disabled={width <= least} aria-label={t('Smaller preview')} title={t('Smaller')}>−</button>}
        {!mini && <button type="button" className="ctv-preview-size" onClick={up} disabled={width >= max} aria-label={t('Larger preview')} title={t('Larger')}>+</button>}
        <button type="button" onClick={() => setLook({ previewSound: !look.previewSound })} aria-pressed={look.previewSound} aria-label={t('Preview sound')} title={look.previewSound ? t('Sound on') : t('Sound off')}>{look.previewSound ? <IconVolume size={15} /> : <IconMute size={15} />}</button>
        <button type="button" disabled={!channel || docked} onClick={() => setDockTv({ key: channel, search: '' })} aria-label={t('Play {channel} in the mini player', { channel: label })} title={t('Mini player')}><IconMini size={15} /></button>
        <button type="button" disabled={!channel} onClick={() => nav(`/tv/watch/${channel}`, { state: { fromGuide: true } })} aria-label={t('Watch {channel} full screen', { channel: label })} title={t('Full screen')}><IconFull size={15} /></button>
        {mini
          ? <button type="button" onClick={() => setLook({ guideFull: false })} aria-label={t('Leave the full-screen guide')} title={t('Leave the full-screen guide')}><IconClose size={15} /></button>
          : <button type="button" onClick={() => setLook({ preview: 'off' })} aria-label={t('Hide the preview')} title={t('Hide the preview')}><IconClose size={15} /></button>}
      </div>
      {mini && info?.now && (
        <div className="ctv-preview-now">
          <b>{info.now.title}</b>
          <span>{t('{start} to {end}', { start: fmtClock(info.now.start), end: fmtClock(info.now.end) })}{info.next ? ' · ' + t('Next: {title}', { title: info.next.title }) : ''}</span>
        </div>
      )}
    </div>
  )
}
