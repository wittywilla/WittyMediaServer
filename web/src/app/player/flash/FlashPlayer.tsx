// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A Flash movie, played by Ruffle in a frame of its own (web/public/ruffle). The frame is sandboxed with no origin, so
// nothing in the movie can reach the app; the app fetches the file as the server's playback gives it and posts the
// bytes in. Nothing runs, and nothing sounds, until the person presses Play. While it is open the place is reported
// as for any title, which is what counts it against screen time (ScreenTime.tsx closes the player when that is over).
// Loaded only when such a title is played (player/mediaSpec.tsx).

import { useEffect, useRef, useState, type KeyboardEvent } from 'react'
import { t } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { isBackKey } from '../../../ui/spatial'
import { getItem, saveProgress, stopPlayback, type Playback } from '../../api/client.generated'
import type { Http } from '../../api/http'
import { Spinner } from '../../ui/parts'
import { SAVE_EVERY_MS } from '../media'
import type { PlayerView } from '../PlayerHost'
import './flash.css'

export default function FlashPlayer({ http, item, playback, view }: { http: Http; item: string; playback: Playback; view: PlayerView }) {
  const [title, setTitle] = useState('')
  const watched = useRef(false)
  const [movie, setMovie] = useState<ArrayBuffer | null>(null)
  const [running, setRunning] = useState(false)
  const [loaded, setLoaded] = useState(false)
  const [failed, setFailed] = useState(false)
  const frame = useRef<HTMLIFrameElement | null>(null)
  const bar = useRef<HTMLDivElement | null>(null)
  const playButton = useRef<HTMLButtonElement | null>(null)

  // There is no small player in the corner for one of these: leaving its page ends it.
  useEffect(() => { if (view.docked) view.close() }, [view])

  useEffect(() => {
    const stop = new AbortController()
    getItem(http, item).then((i) => { watched.current = i.progress?.watched ?? false; setTitle(i.title) }, () => {})
    fetch(playback.url, { credentials: 'same-origin', signal: stop.signal })
      .then((r) => { if (!r.ok) throw new Error(String(r.status)); return r.arrayBuffer() })
      .then(setMovie, () => { if (!stop.signal.aborted) setFailed(true) })
    return () => stop.abort()
  }, [http, item, playback])

  // The server is told when this goes. Waited a moment: React, while developing, takes an effect down and up again.
  const here = useRef(false)
  useEffect(() => {
    here.current = true
    return () => {
      here.current = false
      window.setTimeout(() => { if (!here.current && playback.id) void stopPlayback(http, playback.id).catch(() => {}) })
    }
  }, [http, playback])

  useEffect(() => { if (movie) playButton.current?.focus() }, [movie])
  // Play is gone then: the way back takes the focus.
  useEffect(() => { if (failed) bar.current?.querySelector('button')?.focus() }, [failed])

  useEffect(() => {
    if (!running) return
    const keep = () => { void saveProgress(http, playback.version ?? item, { positionMs: 0, watched: watched.current }).catch(() => {}) }
    keep()
    const every = window.setInterval(keep, SAVE_EVERY_MS)
    return () => window.clearInterval(every)
  }, [running, http, item, playback])

  useEffect(() => {
    if (!running || !movie) return
    const heard = (e: MessageEvent) => {
      // The frame has no origin of its own, which is sent as "null".
      const from = frame.current?.contentWindow
      if (!from || e.source !== from || e.origin !== 'null') return
      const what = (e.data as { flash?: unknown } | null)?.flash
      if (what === 'ready') from.postMessage({ flash: 'load', movie }, '*') // '*': an opaque origin takes no other
      else if (what === 'loaded') { setLoaded(true); frame.current?.focus() }
      else if (what === 'failed') { setFailed(true); setRunning(false) }
      else if (what === 'back') bar.current?.querySelector('button')?.focus()
    }
    window.addEventListener('message', heard)
    return () => window.removeEventListener('message', heard)
  }, [running, movie])

  const again = () => {
    frame.current?.focus()
    frame.current?.contentWindow?.postMessage({ flash: 'focus' }, '*')
  }
  const keys = (e: KeyboardEvent) => {
    if (e.defaultPrevented || !(e.key === 'Escape' || isBackKey(e))) return
    e.preventDefault()
    e.stopPropagation()
    view.close()
  }

  if (view.docked) return null
  return (
    <div className="ap ap-full flash" role="region" aria-label={title || t('Playing')} tabIndex={-1} onKeyDown={keys}>
      <div ref={bar} className="flash-bar">
        <Button onClick={view.close}>{t('Back')}</Button>
        <h1>{title}</h1>
        {running && <Button onClick={again}>{t('Back to the game')}</Button>}
      </div>
      <div className="flash-stage">
        {running && <iframe ref={frame} src="/ruffle/frame.html" sandbox="allow-scripts" allow="autoplay; gamepad" referrerPolicy="no-referrer" data-own-pad="" title={title || t('Playing')} />}
        {!running && !failed && <Button ref={playButton} variant="primary" busy={!movie} onClick={() => setRunning(true)}>{t('Play')}</Button>}
        {failed && <p role="alert">{t('This Flash movie couldn’t be played.')}</p>}
        {running && !loaded && <div className="flash-wait"><Spinner /></div>}
      </div>
      {running && <p className="flash-hint">{t('Press Back, Escape or the controller’s View button to reach the buttons above.')}</p>}
    </div>
  )
}
