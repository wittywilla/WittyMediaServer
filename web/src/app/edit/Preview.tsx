// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The title, to find a time in: asked of the server when the person wants it, and stopped when the dialog closes.
// It keeps no place: watching here doesn't mark anything watched.

import { useEffect, useRef, useState, type MutableRefObject } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { startPlayback, stopPlayback, type Playback } from '../api/client.generated'
import { thisDevice } from '../player/device'
import { isHls, playedElsewhere } from '../player/media'
import { useSession } from '../session'
import { why } from '../words'

export function Preview({ itemId, position }: { itemId: string; position: MutableRefObject<() => number> }) {
  const { http } = useSession()
  const [wanted, setWanted] = useState(false)
  const [play, setPlay] = useState<Playback | null>(null)
  const [err, setErr] = useState('')
  const video = useRef<HTMLVideoElement>(null)
  position.current = () => (play && video.current ? video.current.currentTime : NaN)
  useEffect(() => {
    if (!wanted) return
    let live = true, id = ''
    startPlayback(http, itemId, { device: thisDevice(), positionMs: 0 }).then((p) => {
      if (!live) { if (p.id) void stopPlayback(http, p.id).catch(() => {}); return }
      id = p.id
      if (playedElsewhere(p) !== undefined) setErr(t('This title has no preview here.')); else setPlay(p)
    }, (e) => { if (live) setErr(why(e)) })
    return () => { live = false; if (id) void stopPlayback(http, id).catch(() => {}) }
  }, [http, itemId, wanted])
  useEffect(() => {
    const v = video.current
    if (!play || !v) return
    let live = true
    let hls: { destroy: () => void } | null = null
    const failed = () => { if (live) setErr(t('The preview couldn’t be played.')) }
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
  return (
    <div className="te-stack">
      {!wanted && <div className="te-row"><Button size="sm" onClick={() => setWanted(true)}>{t('Open a preview')}</Button></div>}
      {play && <video ref={video} controls playsInline preload="metadata" aria-label={t('Preview')} style={{ inlineSize: '100%', maxBlockSize: '35vh' }} />}
      {err && <p className="error" role="alert">{err}</p>}
    </div>
  )
}
