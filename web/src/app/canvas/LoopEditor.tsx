// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The loop editor: a timeline with the part to loop between two handles. Drag a handle to move one end, drag the
// part to move both. For the keyboard each is a slider (arrows a tenth of a second, Shift a second, Page keys five).
// It has pictures along the timeline and the join shown end beside start: read from the video where the browser holds it
// (a clip from this device, or a canvas already made), else asked of the server for a title of its own. The part plays
// round only where the browser holds it. Nothing here plays sound.
import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from 'react'
import { num, t } from '../../i18n'
import { Button } from '../../ui/Button'
import { useFrames } from '../player/useFrame'
import { useSession } from '../session'
import { fitRange, type Range } from './rules'

const PICTURES = 12
const sec = (n: number) => num(n, { minimumFractionDigits: 1, maximumFractionDigits: 1 })

/** Frames of a video the browser can read, from a second element that only ever seeks. */
function usePictures(url: string | undefined, times: number[]) {
  const [pictures, setPictures] = useState<string[]>([])
  const key = times.map((x) => x.toFixed(1)).join(',')
  useEffect(() => {
    setPictures([])
    if (!url || !key) return
    let live = true
    const v = document.createElement('video')
    v.muted = true
    v.preload = 'auto'
    v.crossOrigin = 'use-credentials'
    const wait = (event: string) => new Promise<void>((ok, no) => {
      v.addEventListener(event, () => ok(), { once: true })
      v.addEventListener('error', () => no(new Error(event)), { once: true })
    })
    void (async () => {
      const loaded = wait('loadeddata')
      v.src = url
      await loaded
      const c = document.createElement('canvas')
      c.width = 160
      c.height = Math.max(1, Math.round(160 * (v.videoHeight / (v.videoWidth || 160))))
      const out: string[] = []
      for (const at of key.split(',').map(Number)) {
        const sought = wait('seeked')
        v.currentTime = at
        await sought
        if (!live) return
        c.getContext('2d')?.drawImage(v, 0, 0, c.width, c.height)
        out.push(c.toDataURL('image/jpeg', 0.6))
        setPictures([...out])
      }
    })().catch(() => {}).finally(() => { v.removeAttribute('src'); v.load() })
    return () => { live = false }
  }, [url, key])
  return pictures
}

export function LoopEditor({ url, frames, duration, value, onChange, min, max }: {
  /** Left out for a video the browser can't hold: then it doesn't play round. */
  url?: string
  /** The title the server cuts the pictures from, where there is no `url`. */
  frames?: string
  duration: number; value: Range; onChange: (r: Range) => void; min: number; max: number
}) {
  const track = useRef<HTMLDivElement>(null)
  const video = useRef<HTMLVideoElement>(null)
  const [playing, setPlaying] = useState(false)
  const dur = Math.max(0.1, duration)
  // A long video: the handles work on a minute around the part, and the overview moves the part anywhere.
  const zoomed = dur > 90
  const span = zoomed ? 60 : dur
  const from = zoomed ? Math.max(0, Math.min(dur - span, (value.start + value.end) / 2 - span / 2)) : 0
  const { http } = useSession()
  const times = Array.from({ length: PICTURES }, (_, i) => (dur * (i + 0.5)) / PICTURES)
  const local = usePictures(url, url ? times : [])
  const sent = useFrames(http, url ? null : frames ?? null, times, 160)
  const pictures = url ? local : sent
  const [settled, setSettled] = useState(value)
  useEffect(() => { const id = window.setTimeout(() => setSettled(value), 300); return () => window.clearTimeout(id) }, [value.start, value.end]) // eslint-disable-line react-hooks/exhaustive-deps
  const join = [Math.max(settled.start, settled.end - 0.05), settled.start]
  const localSeam = usePictures(url, url ? join : [])
  const sentSeam = useFrames(http, url ? null : frames ?? null, join, 320)
  const seam = url ? localSeam : sentSeam

  const move = (moving: 'start' | 'end' | 'both', by: number) => {
    const r = moving === 'both' ? { start: value.start + by, end: value.end + by } : { ...value, [moving]: value[moving] + by }
    onChange(fitRange(r, moving, dur, min, max))
  }
  const keys = (moving: 'start' | 'end' | 'both') => (e: KeyboardEvent) => {
    const step = e.key.startsWith('Page') ? 5 : e.shiftKey ? 1 : 0.1
    const rtl = document.dir === 'rtl'
    const up = e.key === 'ArrowUp' || e.key === 'PageUp' || e.key === (rtl ? 'ArrowLeft' : 'ArrowRight')
    const down = e.key === 'ArrowDown' || e.key === 'PageDown' || e.key === (rtl ? 'ArrowRight' : 'ArrowLeft')
    if (!up && !down) return
    e.preventDefault()
    e.stopPropagation()
    move(moving, up ? step : -step)
  }
  const drag = useRef<{ moving: 'start' | 'end' | 'both'; x: number; range: Range } | null>(null)
  const down = (moving: 'start' | 'end' | 'both') => (e: PointerEvent<HTMLElement>) => {
    e.preventDefault()
    e.stopPropagation()
    e.currentTarget.setPointerCapture(e.pointerId)
    e.currentTarget.focus()
    drag.current = { moving, x: e.clientX, range: value }
  }
  const drg = (e: PointerEvent) => {
    const d = drag.current, box = track.current
    if (!d || !box) return
    const by = ((e.clientX - d.x) / box.getBoundingClientRect().width) * span * (document.dir === 'rtl' ? -1 : 1)
    const r = d.moving === 'both' ? { start: d.range.start + by, end: d.range.end + by } : { ...d.range, [d.moving]: d.range[d.moving] + by }
    onChange(fitRange(r, d.moving, dur, min, max))
  }
  const up = () => { drag.current = null }

  useEffect(() => {
    const v = video.current
    if (!v) return
    if (!playing) { v.pause(); return }
    v.muted = true
    const round = () => { if (v.currentTime >= value.end || v.currentTime < value.start - 0.2) v.currentTime = value.start }
    round()
    void v.play().catch(() => setPlaying(false))
    const id = window.setInterval(round, 50)
    return () => window.clearInterval(id)
  }, [playing, value.start, value.end])
  useEffect(() => { const v = video.current; if (v && !playing && v.readyState > 0) v.currentTime = value.start }, [value.start, playing])

  const at = (s: number) => ((s - from) / span) * 100 + '%'
  const handle = (moving: 'start' | 'end', label: string) => (
    <span role="slider" tabIndex={0} className={'cv-handle cv-' + moving} style={{ insetInlineStart: at(value[moving]) }}
      aria-label={label} aria-valuemin={0} aria-valuemax={Math.round(dur * 10) / 10} aria-valuenow={value[moving]} aria-valuetext={t('{n} s', { n: sec(value[moving]) })}
      onKeyDown={keys(moving)} onPointerDown={down(moving)} onPointerMove={drg} onPointerUp={up} onPointerCancel={up} />
  )
  return (
    <div className="cv-editor">
      {url && <video ref={video} className="cv-preview" src={url} muted playsInline preload="metadata" crossOrigin="use-credentials" aria-label={t('The part that loops')} />}
      {!!pictures.length && <div className="cv-strip" aria-hidden="true">{pictures.map((p, i) => <img key={i} src={p} alt="" />)}</div>}
      {zoomed && <label className="cv-over"><span>{t('Where in the video')}</span>
        <input type="range" min={0} max={Math.max(0, Math.round(dur - (value.end - value.start)))} step={1} value={Math.round(value.start)}
          aria-valuetext={t('{n} s', { n: sec(value.start) })} onChange={(e) => move('both', Number(e.target.value) - value.start)} /></label>}
      <div className="cv-track" ref={track}>
        <span role="slider" tabIndex={0} className="cv-part" style={{ insetInlineStart: at(value.start), inlineSize: ((value.end - value.start) / span) * 100 + '%' }}
          aria-label={t('The whole part')} aria-valuemin={0} aria-valuemax={Math.round(dur * 10) / 10} aria-valuenow={value.start} aria-valuetext={t('{start} to {end} s', { start: sec(value.start), end: sec(value.end) })}
          onKeyDown={keys('both')} onPointerDown={down('both')} onPointerMove={drg} onPointerUp={up} onPointerCancel={up} />
        {handle('start', t('Start of the loop'))}
        {handle('end', t('End of the loop'))}
      </div>
      <p role="status">{t('{n} s from {start} to {end}', { n: sec(value.end - value.start), start: sec(value.start), end: sec(value.end) })}</p>
      {url && <Button size="sm" aria-pressed={playing} onClick={() => setPlaying(!playing)}>{playing ? t('Stop playing the loop') : t('Play the loop')}</Button>}
      {seam.length === 2 && <div className="cv-seam"><figure><img src={seam[0]} alt="" /><figcaption>{t('Last frame')}</figcaption></figure><figure><img src={seam[1]} alt="" /><figcaption>{t('First frame')}</figcaption></figure></div>}
    </div>
  )
}
