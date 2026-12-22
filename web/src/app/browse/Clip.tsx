// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A creator's video on its own page or in the upright feed: the server says how to play it, the browser plays it, the
// place is kept and the server is told when it stops.

import { useEffect, useRef, useState, type VideoHTMLAttributes } from 'react'
import { t } from '../../i18n'
import { recordView, saveProgress, startPlayback, stopPlayback, type Playback } from '../api/client.generated'
import { thisDevice } from '../player/device'
import { isHls, progressOf, SAVE_EVERY_MS } from '../player/media'
import { asked, deviceChoice, holds } from '../player/quality'
import { streamingSoon } from '../player/streaming'
import { useSession } from '../session'
import { why } from '../words'

type Own = {
  id: string
  label: string
  restart?: boolean
  /** Subtitles by their index; null for none; not set, what the server picks. */
  subtitle?: number | null
  /** A new value asks the server again, at the same place (the picture size or data rate was chosen). */
  quality?: number
  onPlayback?: (p: Playback) => void
}

export function Clip({ id, label, restart, subtitle, quality, onPlayback, ...video }: Own & VideoHTMLAttributes<HTMLVideoElement> & { ref?: (v: HTMLVideoElement | null) => void }) {
  const { http } = useSession()
  const element = useRef<HTMLVideoElement | null>(null)
  const [failure, setFailure] = useState('')
  const [playback, setPlayback] = useState<Playback | null>(null)
  const { ref, ...rest } = video
  const muted = rest.muted
  // Where it is, kept from one stream of this video to the next.
  const kept = useRef<{ id: string; ms: number } | null>(null)
  const told = useRef(onPlayback)
  told.current = onPlayback
  const chosen = playback?.subtitleTracks.find((s) => s.index === subtitle)
  // Subtitles the browser can't draw are burned into the picture, which takes a new stream; so does taking them away.
  const burned = subtitle !== undefined && subtitle !== null && !!playback && !chosen?.url ? subtitle : undefined
  // The place and what was watched.
  useEffect(() => {
    const v = element.current
    if (!v) return
    let saved = 0
    let watched = 0
    let last = 0
    const save = () => { if (v.currentTime > 0) void saveProgress(http, id, progressOf(v.currentTime, v.duration)).catch(() => {}) }
    const tick = () => {
      // Time really played, not jumps along the bar.
      const step = v.currentTime - last
      if (step > 0 && step < 2) watched += step
      last = v.currentTime
      if (v.currentTime > 0) kept.current = { id, ms: Math.round(v.currentTime * 1000) }
      if (Date.now() - saved > SAVE_EVERY_MS) { saved = Date.now(); save() }
    }
    v.addEventListener('timeupdate', tick)
    v.addEventListener('pause', save)
    return () => {
      v.removeEventListener('timeupdate', tick)
      v.removeEventListener('pause', save)
      save()
      if (watched >= 1) {
        const completed = Number.isFinite(v.duration) && watched >= v.duration * 0.9
        void recordView(http, id, { seconds: Math.round(watched), completed, skipped: !completed && watched < 3 }).catch(() => {})
      }
    }
  }, [http, id])
  // The stream.
  useEffect(() => {
    const v = element.current
    if (!v) return
    let on = true
    let hls: { destroy: () => void } | null = null
    let playing = ''
    const play = () => { void v.play().catch(() => { if (on && !v.muted) { v.muted = true; void v.play().catch(() => {}) } }) }
    setFailure('')
    const from = kept.current?.id === id ? kept.current.ms : restart ? 0 : undefined
    void (async () => {
      const mine = await streamingSoon(http)
      const p = await startPlayback(http, id, {
        ...asked(thisDevice(), mine ? holds(mine, deviceChoice(mine.away ? 'away' : 'home')) : undefined),
        ...(from === undefined ? {} : { positionMs: from }),
        ...(burned === undefined ? {} : { subtitleTrack: burned }),
      })
      if (!on) { if (p.id) void stopPlayback(http, p.id).catch(() => {}); return }
      playing = p.id
      setPlayback(p)
      told.current?.(p)
      v.muted = !!muted
      if (isHls(p) && !v.canPlayType('application/vnd.apple.mpegurl')) {
        const { default: Hls } = await import('hls.js')
        if (!on) return
        const h = new Hls({ startPosition: p.positionMs / 1000 })
        hls = h
        h.loadSource(p.url)
        h.attachMedia(v)
      } else {
        v.src = p.url
        const at = () => { v.currentTime = p.positionMs / 1000; v.removeEventListener('loadedmetadata', at) }
        v.addEventListener('loadedmetadata', at)
      }
      play()
    })().catch((e) => { if (on) setFailure(why(e)) })
    return () => {
      on = false
      if (playing) void stopPlayback(http, playing).catch(() => {})
      hls?.destroy()
      v.removeAttribute('src')
      v.load()
    }
  }, [http, id, quality, burned]) // eslint-disable-line react-hooks/exhaustive-deps
  // Subtitles the browser draws are only shown or hidden.
  useEffect(() => {
    const tracks = element.current?.textTracks
    if (!tracks || !playback) return
    const show = subtitle === undefined ? playback.subtitleTrack ?? playback.subtitleTracks.find((s) => s.default && s.url)?.index : subtitle
    for (const track of Array.from(tracks)) track.mode = track.id === String(show) ? 'showing' : 'disabled'
  }, [subtitle, playback])
  useEffect(() => { if (element.current) element.current.muted = !!muted }, [muted])
  return (<>
    <video {...rest} ref={(v) => { element.current = v; ref?.(v) }} aria-label={label} playsInline crossOrigin="use-credentials">
      {playback?.subtitleTracks.filter((s) => s.url).map((s) => <track key={s.index} id={String(s.index)} kind="subtitles" src={s.url} srcLang={s.language} label={s.title || s.language || String(s.index)} />)}
    </video>
    {failure && <div className="error" role="alert">{t('This video couldn’t be played.')} {failure}</div>}
  </>)
}
