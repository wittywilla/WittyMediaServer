// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The title, to find a time in: asked of the server when it is first wanted, and stopped when the dialog closes. It
// starts muted and keeps no place: watching here doesn't mark anything watched.

import { useEffect, useImperativeHandle, useRef, useState, type Ref } from 'react'
import { t } from '../../i18n'
import { startPlayback, stopPlayback, type Playback } from '../api/client.generated'
import { thisDevice } from '../player/device'
import { isHls, playedElsewhere } from '../player/media'
import { useSession } from '../session'
import { why } from '../words'
import { frameOf } from './timelineModel.ts'

export type PreviewHandle = {
  /** Where it is, in seconds; NaN while there is nothing to tell. */
  now: () => number
  /** Shows a moment without playing. */
  seek: (to: number) => void
  /** Plays from a moment, and pauses at `until` when given. */
  playFrom: (from: number, until?: number) => void
  /** Whether a seek costs little: a converted stream is started again by one. */
  cheap: () => boolean
}

export function Preview({ itemId, handle, onDuration, onFrame, onTime }: {
  itemId: string
  handle: Ref<PreviewHandle>
  onDuration: (seconds: number) => void
  onFrame: (seconds: number) => void
  onTime: (seconds: number) => void
}) {
  const { http } = useSession()
  const [play, setPlay] = useState<Playback | null>(null)
  const [err, setErr] = useState('')
  const video = useRef<HTMLVideoElement>(null)
  // What was asked for before the video was ready.
  const wanted = useRef<{ from: number; play: boolean } | null>(null)
  const until = useRef(Infinity)
  const ready = () => !!video.current && video.current.readyState > 0
  const go = (from: number, start: boolean) => {
    const v = video.current
    if (!v || !ready()) { wanted.current = { from, play: start }; return }
    v.currentTime = Math.max(0, from)
    if (start) void v.play().catch(() => {})
  }
  useImperativeHandle(handle, () => ({
    now: () => (ready() ? video.current!.currentTime : NaN),
    seek: (to) => { until.current = Infinity; video.current?.pause(); go(to, false) },
    playFrom: (from, end) => { until.current = end ?? Infinity; go(from, true) },
    cheap: () => !!play && !isHls(play),
  }))

  useEffect(() => {
    let live = true, id = ''
    startPlayback(http, itemId, { device: thisDevice(), positionMs: 0 }).then((p) => {
      if (!live) { if (p.id) void stopPlayback(http, p.id).catch(() => {}); return }
      id = p.id
      if (playedElsewhere(p) !== undefined) setErr(t('This title has no preview here.')); else setPlay(p)
    }, (e) => { if (live) setErr(why(e)) })
    return () => { live = false; if (id) void stopPlayback(http, id).catch(() => {}) }
  }, [http, itemId])

  useEffect(() => {
    const v = video.current
    if (!play || !v) return
    let live = true
    let hls: { destroy: () => void } | null = null
    const failed = () => { if (live) setErr(t('The preview couldn’t be played.')) }
    v.muted = true
    if (isHls(play) && !v.canPlayType('application/vnd.apple.mpegurl')) {
      void import('hls.js').then(({ default: Hls }) => {
        if (!live) return
        if (!Hls.isSupported()) { failed(); return }
        const h = new Hls({ capLevelToPlayerSize: true, maxBufferLength: 8 })
        hls = h
        h.on(Hls.Events.ERROR, (_e, d) => { if (d.fatal) failed() })
        h.loadSource(play.url)
        h.attachMedia(v)
      }, failed)
    } else v.src = play.url
    return () => { live = false; hls?.destroy(); v.removeAttribute('src'); v.load() }
  }, [play])

  // One frame's length, told from the frames the browser draws while it plays (where it says).
  useEffect(() => {
    const v = video.current
    if (!play || !v || !('requestVideoFrameCallback' in v)) return
    let id = 0
    const moments: number[] = []
    const seen = (_: number, frame: { mediaTime: number }) => {
      moments.push(frame.mediaTime)
      const one = frameOf(moments.slice(-30))
      if (one) onFrame(one)
      if (moments.length < 60) id = v.requestVideoFrameCallback(seen)
    }
    id = v.requestVideoFrameCallback(seen)
    return () => v.cancelVideoFrameCallback(id)
  }, [play]) // eslint-disable-line react-hooks/exhaustive-deps

  return (
    <>
      {err && <p className="error" role="alert">{err}</p>}
      <video ref={video} controls muted playsInline preload="metadata" aria-label={t('Preview')} className="tl-video"
        onLoadedMetadata={(e) => {
          if (Number.isFinite(e.currentTarget.duration)) onDuration(e.currentTarget.duration)
          const w = wanted.current
          wanted.current = null
          if (w) go(w.from, w.play)
        }}
        onTimeUpdate={(e) => {
          onTime(e.currentTarget.currentTime)
          if (e.currentTarget.currentTime >= until.current) { until.current = Infinity; e.currentTarget.pause() }
        }} />
    </>
  )
}
