// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A creator's video on its own page or in the upright feed: the server says how to play it, the browser plays it, the
// place is kept and the server is told when it stops.

import { useEffect, useRef, useState, type VideoHTMLAttributes } from 'react'
import { t } from '../../i18n'
import { recordView, saveProgress, startPlayback, stopPlayback } from '../api/client.generated'
import { thisDevice } from '../player/device'
import { isHls, progressOf, SAVE_EVERY_MS } from '../player/media'
import { useSession } from '../session'
import { why } from '../words'

export function Clip({ id, label, restart, ...video }: { id: string; label: string; restart?: boolean } & VideoHTMLAttributes<HTMLVideoElement> & { ref?: (v: HTMLVideoElement | null) => void }) {
  const { http } = useSession()
  const element = useRef<HTMLVideoElement | null>(null)
  const [failure, setFailure] = useState('')
  const { ref, ...rest } = video
  const muted = rest.muted
  useEffect(() => {
    const v = element.current
    if (!v) return
    let on = true
    let hls: { destroy: () => void } | null = null
    let playback = ''
    let saved = 0
    let watched = 0
    let last = 0
    const save = () => { if (v.currentTime > 0) void saveProgress(http, id, progressOf(v.currentTime, v.duration)).catch(() => {}) }
    const tick = () => {
      // Time really played, not jumps along the bar.
      const step = v.currentTime - last
      if (step > 0 && step < 2) watched += step
      last = v.currentTime
      if (Date.now() - saved > SAVE_EVERY_MS) { saved = Date.now(); save() }
    }
    v.addEventListener('timeupdate', tick)
    v.addEventListener('pause', save)
    const play = () => { void v.play().catch(() => { if (on && !v.muted) { v.muted = true; void v.play().catch(() => {}) } }) }
    setFailure('')
    startPlayback(http, id, { device: thisDevice(), ...(restart ? { positionMs: 0 } : {}) }).then(async (p) => {
      if (!on) { if (p.id) void stopPlayback(http, p.id).catch(() => {}); return }
      playback = p.id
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
    }).catch((e) => { if (on) setFailure(why(e)) })
    return () => {
      on = false
      v.removeEventListener('timeupdate', tick)
      v.removeEventListener('pause', save)
      save()
      if (watched >= 1) {
        const completed = Number.isFinite(v.duration) && watched >= v.duration * 0.9
        void recordView(http, id, { seconds: Math.round(watched), completed, skipped: !completed && watched < 3 }).catch(() => {})
      }
      if (playback) void stopPlayback(http, playback).catch(() => {})
      hls?.destroy()
      v.removeAttribute('src')
      v.load()
    }
  }, [http, id]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { if (element.current) element.current.muted = !!muted }, [muted])
  return (<>
    <video {...rest} ref={(v) => { element.current = v; ref?.(v) }} aria-label={label} playsInline />
    {failure && <div className="error" role="alert">{t('This video couldn’t be played.')} {failure}</div>}
  </>)
}
