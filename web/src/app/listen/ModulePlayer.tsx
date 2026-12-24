// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A module's station or episode in the app's own player: asked for by the module's key or an item
// (openModulePlay), gone on through its queue, its place told to the server and its addresses renewed.
import { useCallback, useEffect, useRef, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { toast } from '../../ui/Toast'
import { nextModulePlay, openModulePlay, previousModulePlay, renewModulePlay, saveModulePlayProgress, stopPlayback } from '../api/client.generated'
import type { Http } from '../api/http'
import { streamPath } from '../player/media'
import type { PlayerView } from '../player/PlayerHost'
import { why } from '../words'
import { moduleStream, type ModuleStream } from './modulePlay'
import { pressed } from '../music/useEngine'
import StreamPlayer from './StreamPlayer'
import '../music/music.css'

export default function ModulePlayer({ http, module, what, view }: { http: Http; module: string; what: { key?: string; item?: string }; view: PlayerView }) {
  const [now, setNow] = useState<{ stream: ModuleStream; count: number } | null>(null)
  const [failed, setFailed] = useState('')
  const nav = useNavigate()
  const address = useRef('')
  const session = useRef('')
  const asked = useRef(pressed())

  // A video is the video player's: it goes there by its address.
  const take = useCallback((next: { stream: ModuleStream; count: number }) => {
    session.current = next.stream.session
    if (next.stream.kind === 'video') { void nav(streamPath(next.stream.url, { title: next.stream.title ?? '' }), { replace: true }); return }
    address.current = next.stream.url
    setNow(next)
  }, [nav])

  useEffect(() => {
    let gone = false
    openModulePlay(http, { module, ...what }).then((r) => r.json()).then((answer) => {
      const next = moduleStream(answer)
      if (gone) { if (next) void stopPlayback(http, next.stream.session).catch(() => {}) }
      else if (next) take(next)
      else setFailed(t('This couldn’t be played. Open it again from its page.'))
    }, (e) => { if (!gone) setFailed(why(e)) })
    return () => {
      gone = true
      if (session.current) void stopPlayback(http, session.current).catch(() => {})
    }
  }, [http, module, what.key, what.item]) // eslint-disable-line react-hooks/exhaustive-deps

  // Fresh addresses a minute before these run out. What is being read isn't cut: they are for the next try.
  const [round, setRound] = useState(0)
  const playing = now?.stream
  useEffect(() => {
    if (!playing?.renew || !playing.ttl) return
    const id = window.setTimeout(() => {
      renewModulePlay(http, playing.session).then((r) => r.json()).then((s: { url?: string }) => {
        const next = moduleStream({ type: 'play', url: s.url, params: s })
        if (next) address.current = next.stream.url
        setRound((n) => n + 1)
      }, () => {})
    }, Math.max(30, playing.ttl - 60) * 1000)
    return () => window.clearTimeout(id)
  }, [http, playing, round])

  const step = async (forward: boolean) => {
    asked.current = true
    try {
      const r = await (forward ? nextModulePlay : previousModulePlay)(http, session.current)
      if (r.status === 204) return
      const next = moduleStream(await r.json())
      if (next) take({ stream: next.stream, count: now?.count ?? 1 })
    } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const report = (position: number, paused: boolean, watched?: boolean) => {
    if (!session.current) return
    saveModulePlayProgress(http, session.current, { position: Math.max(0, position), paused, ...(watched ? { watched } : {}) }).catch((e: { status?: number }) => {
      // Over, or screen time is up: the player stops.
      if (e.status === 403) { toast(why(e), { tone: 'warn' }); view.close() }
    })
  }

  if (!now) {
    return (
      <div className={view.docked ? 'mu mu-bar' : 'mu mu-full'}>
        <div className="mu-main">
          {failed ? <p className="error" role="alert">{failed}</p> : <p className="mu-sub" role="status">{t('Connecting…')}</p>}
          <Button autoFocus onClick={view.close}>{t('Close')}</Button>
        </div>
      </div>
    )
  }
  const s = now.stream
  const many = now.count > 1
  return (
    <StreamPlayer key={s.url} http={http} url={s.url} title={s.title} view={view}
      what={s.live ? { kind: 'station', now: '' } : { kind: 'episode', place: '' }}
      module={{ pressed: asked.current, stream: s, address: () => address.current, report, ...(many || s.previous ? { previous: () => void step(false) } : {}), ...(many || s.next ? { next: () => void step(true) } : {}) }} />
  )
}
