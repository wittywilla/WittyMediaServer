// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useRef, useState } from 'react'
import type { Http } from '../../app/api/http'
import { eyeRects, subWindow, SUB_WINDOW, type Rect } from './plan'
import type { SubEvent, TitleView } from './types'
import { subpicUrl, subsPath } from './urls'

// design-ok: subtitles are the disc's own, in its colours; these are what it leaves out
const SUB_COLOUR = '#fff', SUB_SHADOW = '0 0 3px #000, 0 0 3px #000'

/** How many two-minute windows of subtitles are kept. */
const SUB_KEPT = 6

/** A text-shadow ring in the disc's outline colour (#rrggbb), or nothing when it names none. */
const outlineShadow = (c?: string) => (c && /^#[0-9a-fA-F]{6}$/.test(c) ? [[-1, -1], [1, -1], [-1, 1], [1, 1], [0, 0]].map(([x, y]) => `${x}px ${y}px 2px ${c}`).join(', ') : undefined)

/**
 * SubtitleLayer draws the disc's own subtitles over the video: pictures, or text in the browser's type. They are
 * fetched in two-minute windows around the playhead. `size` scales them around their bottom centre (bigger captions grow
 * upwards, like a TV setting). `clear` is how much of the player's bottom the controls cover when shown: subtitles move
 * up out of their way, and back down when the controls hide. `forced` draws the disc's forced captions while subtitles are off.
 */
export function SubtitleLayer({ http, base, sid, video, title, rect, size = 1, stageH = 0, clear = 0, forced = true }: {
  http: Http; base: string; sid: string
  video: React.RefObject<HTMLVideoElement | null>; title: TitleView; rect: Rect; size?: number; stageH?: number; clear?: number; forced?: boolean
}) {
  const stream = title.subtitleStream >= 0 ? title.subtitleStream : forced ? title.forcedStream : -1
  const forcedOnly = title.subtitleStream < 0
  const cache = useRef(new Map<string, SubEvent[] | 'loading'>())
  const [active, setActive] = useState<SubEvent[]>([])
  const ttn = title.ttn
  useEffect(() => {
    const v = video.current
    if (!v || stream < 0) { setActive([]); return }
    let gone = false
    const load = (w: number) => {
      const key = `${ttn}:${stream}:${w}`
      if (cache.current.has(key) || w < 0) return
      cache.current.set(key, 'loading')
      // Only the windows lately asked for are kept: a long film doesn't pile them all up.
      for (const old of cache.current.keys()) { if (cache.current.size <= SUB_KEPT) break; cache.current.delete(old) }
      http.json<SubEvent[]>('GET', subsPath(base, sid, ttn, stream, w * SUB_WINDOW, (w + 1) * SUB_WINDOW))
        .then((events) => { cache.current.set(key, events); if (!gone) upd() })
        .catch(() => cache.current.delete(key))
    }
    const upd = () => {
      const t = v.currentTime
      const { w, prefetch } = subWindow(t)
      load(w)
      if (prefetch) load(w + 1)
      const events = cache.current.get(`${ttn}:${stream}:${w}`)
      const now = Array.isArray(events) ? events.filter((e) => e.start <= t && e.end > t && (!forcedOnly || e.forced)) : []
      setActive((prev) => (prev.length === now.length && prev.every((p, i) => p.pic === now[i].pic && p.start === now[i].start && p.text === now[i].text) ? prev : now))
    }
    upd()
    v.addEventListener('timeupdate', upd)
    v.addEventListener('seeked', upd)
    return () => { gone = true; v.removeEventListener('timeupdate', upd); v.removeEventListener('seeked', upd) }
  }, [http, base, sid, video, ttn, stream, forcedOnly])
  if (!active.length || !title.frameW || stream < 0) return null
  const sx = rect.width / title.frameW, sy = rect.height / title.frameH
  const lowest = Math.max(...active.map((e) => (e.y + e.h) * sy))
  const lift = stageH ? Math.max(0, clear - (stageH - rect.top - lowest)) : 0
  return (
    <div className="dp-sub-layer" style={{ left: rect.left, top: rect.top, width: rect.width, height: rect.height, ['--lift' as string]: `${Math.round(lift)}px` }}>
      {active.map((e) => {
        const w = e.w * sx * size, h = e.h * sy * size
        const cx = (e.x + e.w / 2) * sx, bottom = (e.y + e.h) * sy
        if (e.text != null) {
          // Text subtitles: the disc's words and place, in the browser's type.
          return (
            <div key={`${e.start}-${e.y}`} className="sub-text" style={{
              position: 'absolute', left: e.x * sx, top: e.y * sy, width: e.w * sx, height: e.h * sy, display: 'flex', whiteSpace: 'pre-line',
              justifyContent: e.halign === 1 ? 'flex-start' : e.halign === 3 ? 'flex-end' : 'center',
              alignItems: e.valign === 1 ? 'flex-start' : e.valign === 2 ? 'center' : 'flex-end',
              textAlign: e.halign === 1 ? 'left' : e.halign === 3 ? 'right' : 'center',
              fontSize: (e.size || 42) * sy * size, fontWeight: e.bold ? 700 : 400, fontStyle: e.italic ? 'italic' : undefined,
              color: e.color || SUB_COLOUR, textShadow: outlineShadow(e.outline) ?? SUB_SHADOW,
            }}>{e.text}</div>
          )
        }
        if (!e.pic) return null
        return <img key={`${e.pic}-${e.start}`} src={subpicUrl(base, sid, e.pic)} alt="" style={{ left: cx - w / 2, top: bottom - h, width: w, height: h }} />
      })}
    </div>
  )
}

/**
 * StereoLayer shows 3D video (two views side by side or over-under) as one eye's view, or as red/cyan anaglyph, by
 * drawing the hidden video onto a canvas frame by frame. Anaglyph needs canvas filters (Chromium, Firefox); elsewhere it
 * falls back to one eye.
 */
export function StereoLayer({ video, rect, mode, out }: { video: React.RefObject<HTMLVideoElement | null>; rect: Rect; mode: 'sbs' | 'ou'; out: '2d' | 'anaglyph' }) {
  const canvas = useRef<HTMLCanvasElement | null>(null)
  useEffect(() => {
    const v = video.current, c = canvas.current
    if (!v || !c) return
    const ctx = c.getContext('2d')
    if (!ctx) return
    const anaglyph = out === 'anaglyph' && 'filter' in ctx
    let stop = false, raf = 0
    const paint = () => {
      const W = v.videoWidth, H = v.videoHeight
      if (!W || !H) return
      if (c.width !== W || c.height !== H) { c.width = W; c.height = H }
      const [l, r] = eyeRects(mode, W, H)
      ctx.globalCompositeOperation = 'source-over'
      ctx.filter = anaglyph ? 'url(#dp-an-left)' : 'none'
      ctx.drawImage(v, l.left, l.top, l.width, l.height, 0, 0, W, H)
      if (anaglyph) {
        ctx.globalCompositeOperation = 'lighter'
        ctx.filter = 'url(#dp-an-right)'
        ctx.drawImage(v, r.left, r.top, r.width, r.height, 0, 0, W, H)
        ctx.globalCompositeOperation = 'source-over'
        ctx.filter = 'none'
      }
    }
    const draw = () => {
      if (stop) return
      paint()
      const rvfc = (v as HTMLVideoElement & { requestVideoFrameCallback?: (f: () => void) => number }).requestVideoFrameCallback
      if (typeof rvfc === 'function') rvfc.call(v, draw)
      // Frames of the screen go on while the video stands still: nothing is drawn then.
      else if (!v.paused) raf = requestAnimationFrame(draw)
    }
    const again = () => { if (!('requestVideoFrameCallback' in v)) { cancelAnimationFrame(raf); draw() } }
    v.addEventListener('play', again)
    draw()
    // New frames arrive only while playing; a paused or seeked video is painted once, so switching modes never leaves the picture blank.
    const evs = ['seeked', 'loadeddata', 'pause'] as const
    evs.forEach((e) => v.addEventListener(e, paint))
    return () => { stop = true; cancelAnimationFrame(raf); v.removeEventListener('play', again); evs.forEach((e) => v.removeEventListener(e, paint)) }
  }, [video, mode, out])
  return (
    <>
      <svg className="dp-stereo-defs" aria-hidden="true"><defs>
        <filter id="dp-an-left" colorInterpolationFilters="sRGB"><feColorMatrix type="matrix" values="1 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0 0 0 1 0" /></filter>
        <filter id="dp-an-right" colorInterpolationFilters="sRGB"><feColorMatrix type="matrix" values="0 0 0 0 0  0 1 0 0 0  0 0 1 0 0  0 0 0 1 0" /></filter>
      </defs></svg>
      <canvas ref={canvas} className="dp-stereo" style={{ left: rect.left, top: rect.top, width: rect.width, height: rect.height }} aria-hidden="true" />
    </>
  )
}
