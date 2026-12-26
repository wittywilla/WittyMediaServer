// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The stream in a guide's preview box (sdui slot livePreview): this server's, muted unless the page says otherwise, with
// no controls. One stream plays at a time: while the app's own player is running (not paused or ended), or its picture
// is in this box, this shows
// nothing, as it does where the browser can't play it. It lets go of the stream while the window is
// hidden, so nothing is sent for nobody.

import { useEffect, useRef, useState } from 'react'
import { isHls, ownHlsWhole, streamPlayback } from './media'
import { usePlayerPlaced, usePlayerRunning } from './PlayerHost'

export default function LivePreview({ url, muted, title }: { url: string; muted: boolean; title: string }) {
  const running = usePlayerRunning()
  const placed = usePlayerPlaced()
  const [hidden, setHidden] = useState(document.hidden)
  useEffect(() => {
    const look = () => setHidden(document.hidden)
    document.addEventListener('visibilitychange', look)
    return () => document.removeEventListener('visibilitychange', look)
  }, [])
  return running || placed || hidden ? null : <Stream url={url} muted={muted} title={title} />
}

function Stream({ url, muted, title }: { url: string; muted: boolean; title: string }) {
  const video = useRef<HTMLVideoElement | null>(null)
  const [state, setState] = useState<'waiting' | 'playing' | 'failed'>('waiting')
  useEffect(() => {
    const v = video.current
    if (!v) return
    let on = true
    let hls: { destroy: () => void } | null = null
    const failed = () => { if (on) setState('failed') }
    // Set by hand: React doesn't put `muted` on the element, and a browser starts only a muted video by itself.
    v.muted = muted
    const play = () => { void v.play().catch(() => { if (!on) return; if (v.muted) failed(); else { v.muted = true; void v.play().catch(failed) } }) }
    // A live list grows, and only Apple's own HLS takes one (media.ts): Chromium's says it can and then gives up on a
    // channel that has only just started. There, hls.js waits for it.
    if (isHls(streamPlayback(url)) && !ownHlsWhole()) {
      void import('hls.js').then(({ default: Hls }) => {
        if (!on) return
        if (!Hls.isSupported()) { failed(); return }
        // A small picture needs a small stream and little kept: the size of its box at most.
        const h = new Hls({ capLevelToPlayerSize: true, maxBufferLength: 8, backBufferLength: 0 })
        hls = h
        h.on(Hls.Events.ERROR, (_e, d) => { if (d.fatal) failed() })
        h.loadSource(url)
        h.attachMedia(v)
        play()
      }, failed)
    } else {
      v.src = url
      play()
    }
    return () => { on = false; hls?.destroy(); v.removeAttribute('src'); v.load() }
  }, [url]) // eslint-disable-line react-hooks/exhaustive-deps
  // Sound on or off, without starting the stream again.
  useEffect(() => { if (video.current) video.current.muted = muted }, [muted])
  if (state === 'failed') return null
  return <video ref={video} className="sdui-guide-live" data-on={state === 'playing' ? '' : undefined} aria-label={title} playsInline tabIndex={-1} onPlaying={() => setState('playing')} onError={() => { if (video.current?.getAttribute('src')) setState('failed') }} />
}
