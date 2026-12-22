// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What a watch party plays, kept with the room: this member's own playback of the title (startPlayback, so their limits
// apply as if they watched alone), put at the room's place and nudged when it drifts. It is drawn only after a press
// that joined, so no sound starts by itself.
import { useEffect, useRef, useState, type RefObject } from 'react'
import { t } from '../../i18n'
import { IconExpand, IconMute, IconNext, IconPause, IconPlay, IconPrev, IconVolume } from '../../icons'
import { Button, IconButton } from '../../ui/Button'
import { Field, Select } from '../../ui/Field'
import { getItem, reportSyncState, saveProgress, startPlayback, stopPlayback, type Playback, type SyncCommand, type SyncLimits, type SyncRoom } from '../api/client.generated'
import { thisDevice } from '../player/device'
import { clock, isHls, playedElsewhere, progressOf, SAVE_EVERY_MS, trackName } from '../player/media'
import { asked, deviceChoice, holds } from '../player/quality'
import { streamingSoon } from '../player/streaming'
import { useSession } from '../session'
import { tellTimeOver } from '../timeover'
import { Spinner } from '../ui/parts'
import { why } from '../words'
import { correct, mayPlay, roomPlace } from './party'

export type Send = (command: Omit<SyncCommand, 'member'>, quiet?: boolean) => Promise<void>

const RATES = [0.5, 0.75, 1, 1.25, 1.5, 1.75, 2]
const ADVANCE_AFTER_MS = 2_000
const END_SLACK_S = 0.25
/** A player that was just moved is given this long before it is moved again. */
const SETTLE_MS = 2_000
type Hls = { loadSource: (url: string) => void; attachMedia: (m: HTMLMediaElement) => void; destroy: () => void }
type Chosen = { audioTrack?: number; subtitleTrack?: number }

export function Stage({ room, limits, serverNow, send, held: waitForPress, full, lagging }: {
  room: SyncRoom; limits: SyncLimits; serverNow: () => number; send: Send
  /** Joined by itself: nothing sounds until a press. */
  held?: boolean
  /** What fills the screen: the player with its party beside it. */
  full?: RefObject<HTMLElement | null>
  /** The room stopped waiting for this member. */
  lagging?: boolean
}) {
  const { http } = useSession()
  const video = useRef<HTMLVideoElement | null>(null)
  const now = useRef(room)
  now.current = room
  const sending = useRef(send)
  sending.current = send
  const item = mayPlay(room) ? room.state.itemId! : ''
  const [picked, setPicked] = useState<{ item: string; chosen: Chosen }>({ item: '', chosen: {} })
  const chosen = picked.item === item ? picked.chosen : {}
  const [playback, setPlayback] = useState<Playback | null>(null)
  const [title, setTitle] = useState('')
  const [failed, setFailed] = useState('')
  const [press, setPress] = useState(!!waitForPress)
  const refused = useRef(!!waitForPress)
  const [time, setTime] = useState({ now: 0, duration: 0, buffering: true })
  const [volume, setVolume] = useState(1)
  const [muted, setMuted] = useState(false)
  const [shownSub, setShownSub] = useState<number | null>(null)
  const [held, setHeld] = useState<number | null>(null)

  useEffect(() => {
    setTitle('')
    if (!item) return
    let on = true
    getItem(http, item).then((i) => { if (on) setTitle(i.title) }, () => {})
    return () => { on = false }
  }, [http, item])

  // This member's playback of what the room plays, started again for another title or track.
  useEffect(() => {
    const v = video.current
    setPlayback(null); setFailed('')
    if (!item || !v) return
    let on = true
    let got: Playback | null = null
    let hls: Hls | null = null
    let loaded = () => {}
    void (async () => {
      try {
        const mine = await streamingSoon(http)
        const positionMs = Math.round(roomPlace(now.current.state, serverNow()).at * 1000)
        const p = await startPlayback(http, item, { ...asked(thisDevice(), mine ? holds(mine, deviceChoice(mine.away ? 'away' : 'home')) : undefined), positionMs, ...chosen })
        if (playedElsewhere(p) !== undefined || !p.url) { if (on) setFailed(t('A watch party can’t play this kind of title.')); return }
        if (!on) { if (p.id) void stopPlayback(http, p.id).catch(() => {}); return }
        got = p
        if (isHls(p) && !v.canPlayType('application/vnd.apple.mpegurl')) {
          const { default: Lib } = await import('hls.js')
          if (!on) return
          hls = new Lib({ startPosition: positionMs / 1000 }) as unknown as Hls
          hls.loadSource(p.url)
          hls.attachMedia(v)
        } else {
          v.src = p.url
          loaded = () => { v.currentTime = positionMs / 1000 }
          v.addEventListener('loadedmetadata', loaded, { once: true })
        }
        setPlayback(p)
        setShownSub(p.subtitleTrack ?? p.subtitleTracks.find((s) => s.default && s.url)?.index ?? null)
      } catch (e) { if (on) { setFailed(why(e)); tellTimeOver(e) } }
    })()
    return () => {
      on = false
      if (got && v.readyState > 0) void saveProgress(http, item, progressOf(v.currentTime, v.duration)).catch(() => {})
      if (got?.id) void stopPlayback(http, got.id).catch(() => {})
      v.removeEventListener('loadedmetadata', loaded)
      v.pause()
      hls?.destroy()
      v.removeAttribute('src')
      v.load()
    }
  }, [http, item, chosen.audioTrack, chosen.subtitleTrack]) // eslint-disable-line react-hooks/exhaustive-deps

  // Kept with the room: looked at a few times a second.
  useEffect(() => {
    const v = video.current
    if (!v || !playback) return
    let nudging = false, movedAt = 0, saved = Date.now(), said = '', saidAt = 0
    let advance: ReturnType<typeof setTimeout> | undefined
    let advancing = -1
    const look = () => {
      const r = now.current
      if (!mayPlay(r) || r.state.itemId !== item) { v.pause(); return }
      const duration = Number.isFinite(v.duration) && v.duration > 0 ? v.duration : (playback.runtimeMs ?? 0) / 1000
      const place = roomPlace(r.state, serverNow())
      const over = duration > 0 && (v.ended || place.at >= duration - END_SLACK_S)
      if (v.readyState > 0 && !v.seeking && !over) {
        const want = correct(v.currentTime, place.at, place.running, r.state.rate || 1, nudging, limits)
        nudging = want.nudging
        v.playbackRate = want.rate
        if (want.seek !== undefined && Date.now() - movedAt > SETTLE_MS) { movedAt = Date.now(); v.currentTime = Math.max(0, want.seek) }
      }
      if (place.running && v.paused && !v.ended && !over && !refused.current) {
        void v.play().catch((e: Error) => { if (e.name === 'NotAllowedError') { refused.current = true; setPress(true) } })
      } else if (!place.running && !v.paused) v.pause()
      const ready = v.readyState >= 3 && !v.seeking && !refused.current
      const key = r.state.rev + (ready ? ':ready' : ':buffering')
      if (key !== said && Date.now() - saidAt > 300) {
        said = key; saidAt = Date.now()
        void reportSyncState(http, r.id, { member: r.you, state: ready ? 'ready' : 'buffering', rev: r.state.rev }).catch(() => { said = '' })
      }
      // At the end, whoever may steer moves the queue on; ifSeq makes only the first of them count.
      if (over && r.canControl && !r.state.paused && r.state.index + 1 < r.queue.length && advancing !== r.state.index) {
        advancing = r.state.index
        const { seq, index } = r.state
        advance = setTimeout(() => { if (now.current.state.index === index) void sending.current({ type: 'next', ifSeq: seq }, true) }, ADVANCE_AFTER_MS)
      }
      setTime({ now: v.currentTime, duration, buffering: place.running && v.readyState < 3 })
      if (place.running && v.readyState > 0 && Date.now() - saved >= SAVE_EVERY_MS) {
        saved = Date.now()
        void saveProgress(http, item, progressOf(v.currentTime, v.duration)).catch(() => {})
      }
    }
    const id = setInterval(look, 250)
    return () => { clearInterval(id); clearTimeout(advance) }
  }, [http, playback, item, limits, serverNow])

  useEffect(() => { const v = video.current; if (v) { v.volume = volume; v.muted = muted } }, [volume, muted, playback])
  useEffect(() => {
    const v = video.current
    if (!v) return
    for (let i = 0; i < v.textTracks.length; i++) v.textTracks[i].mode = String(shownSub) === v.textTracks[i].id ? 'showing' : 'disabled'
  }, [shownSub, playback, time.duration])

  const join = () => { refused.current = false; setPress(false); void video.current?.play().catch(() => { refused.current = true; setPress(true) }) }
  const s = room.state
  const can = room.canControl && !!item
  const seek = (to: number) => void send({ type: 'seek', positionSec: Math.max(0, time.duration > 0 ? Math.min(to, time.duration) : to) })
  const release = () => { if (held !== null) { seek(held); setHeld(null) } }
  const words = { track: (n: number) => t('Track {n}', { n }), forced: t('forced') }
  const pickSub = (index: number) => {
    const track = playback?.subtitleTracks.find((x) => x.index === index)
    const burned = playback?.subtitleTrack !== undefined
    // Drawn by the browser: only shown. Burned into the picture: asked for again.
    if (index < 0 || track?.url) { setShownSub(index < 0 ? null : index); if (burned) setPicked({ item, chosen: { audioTrack: playback?.audioTrack } }); return }
    setShownSub(null)
    setPicked({ item, chosen: { audioTrack: playback?.audioTrack, subtitleTrack: index } })
  }
  const shown = held ?? time.now
  const holding = room.members.filter((m) => !m.you && (m.state === 'loading' || m.state === 'buffering')).map((m) => m.name)
  const waiting = !room.state.waiting ? (lagging ? t('The party isn’t waiting for you. You will catch up.') : '')
    : holding.length ? t('Waiting for {names}', { names: holding.join(', ') }) : t('Waiting for everyone to be ready')

  return (
    <div className="pt-stage" role="group" aria-label={title || t('Watch party player')}>
      <div className="pt-screen">
        <video ref={video} playsInline preload="auto" crossOrigin="use-credentials">
          {playback?.subtitleTracks.filter((x) => x.url).map((x, n) => (
            <track key={x.index} id={String(x.index)} kind="subtitles" src={x.url} srcLang={x.language} label={trackName(x, n, words)} />
          ))}
        </video>
        <p className="pt-wait" role="status">{item ? waiting : ''}</p>
        {!item && <p className="pt-over" role="status">{room.timeUp ? t('Your screen time is over for now. The party goes on without you.') : room.blocked ? t('This profile may not watch what is playing now.') : t('Nothing is playing.')}</p>}
        {item && failed && <p className="pt-over" role="alert">{failed}</p>}
        {item && !failed && (!playback || time.buffering) && !press && <div className="pt-over"><Spinner /></div>}
        {press && <div className="pt-over"><Button variant="primary" size="big" onClick={join}>{t('Press to watch along')}</Button></div>}
      </div>
      <p className="pt-title">{title}</p>
      <div className="pt-line">
        <span aria-hidden="true">{clock(shown)}</span>
        <input type="range" className="pt-range" min={0} max={Math.max(1, Math.floor(time.duration))} step={1} value={Math.floor(Math.min(shown, Math.max(1, time.duration)))}
          disabled={!can} aria-label={t('Seek for everyone')} aria-valuetext={t('{now} of {total}', { now: clock(shown), total: clock(time.duration) })}
          onChange={(e) => setHeld(Number(e.target.value))} onPointerUp={release} onKeyUp={release} onBlur={release} />
        <span aria-hidden="true">{clock(time.duration)}</span>
      </div>
      <div className="pt-keys">
        {room.queue.length > 1 && <IconButton label={t('Previous')} disabled={!room.canControl || s.index === 0} onClick={() => void send({ type: 'previous', ifSeq: s.seq })}><IconPrev /></IconButton>}
        <Button size="sm" aria-label={t('Back {n} seconds', { n: 10 })} disabled={!can} onClick={() => seek(time.now - 10)}>−10 s</Button>
        <IconButton label={s.paused ? t('Play for everyone') : t('Pause for everyone')} disabled={!can} onClick={() => { refused.current = false; setPress(false); void send({ type: s.paused ? 'play' : 'pause' }) }}>{s.paused ? <IconPlay /> : <IconPause />}</IconButton>
        <Button size="sm" aria-label={t('Forward {n} seconds', { n: 30 })} disabled={!can} onClick={() => seek(time.now + 30)}>+30 s</Button>
        {room.queue.length > 1 && <IconButton label={t('Next')} disabled={!room.canControl || s.index + 1 >= room.queue.length} onClick={() => void send({ type: 'next', ifSeq: s.seq })}><IconNext /></IconButton>}
        <IconButton label={muted ? t('Unmute') : t('Mute')} onClick={() => setMuted(!muted)}>{muted ? <IconMute /> : <IconVolume />}</IconButton>
        <input type="range" className="pt-volume" min={0} max={1} step={0.05} value={muted ? 0 : volume} aria-label={t('Volume on this device')} onChange={(e) => { setVolume(Number(e.target.value)); setMuted(false) }} />
        <IconButton label={t('Full screen')} onClick={() => { if (document.fullscreenElement) void document.exitFullscreen(); else void full?.current?.requestFullscreen?.() }}><IconExpand /></IconButton>
      </div>
      {!room.canControl && <p className="pt-note">{t('Only the host controls this watch party.')}</p>}
      <div className="pt-picks">
        {(playback?.audioTracks.length ?? 0) > 1 && (
          <Field label={t('Audio')}>
            <Select value={String(playback!.audioTrack ?? playback!.audioTracks.find((x) => x.default)?.index ?? playback!.audioTracks[0].index)}
              onChange={(e) => setPicked({ item, chosen: { audioTrack: Number(e.target.value), subtitleTrack: playback!.subtitleTrack } })}>
              {playback!.audioTracks.map((x, n) => <option key={x.index} value={x.index}>{trackName(x, n, words)}</option>)}
            </Select>
          </Field>
        )}
        {(playback?.subtitleTracks.length ?? 0) > 0 && (
          <Field label={t('Subtitles')}>
            <Select value={String(shownSub ?? playback!.subtitleTrack ?? -1)} onChange={(e) => pickSub(Number(e.target.value))}>
              <option value={-1}>{t('Off')}</option>
              {playback!.subtitleTracks.map((x, n) => <option key={x.index} value={x.index}>{trackName(x, n, words)}</option>)}
            </Select>
          </Field>
        )}
        <Field label={t('Speed for everyone')}>
          <Select value={String(s.rate || 1)} disabled={!can} onChange={(e) => void send({ type: 'rate', rate: Number(e.target.value) })}>
            {[...new Set([...RATES, s.rate || 1])].sort((a, b) => a - b).map((x) => <option key={x} value={x}>{x === 1 ? t('Normal') : `${x}×`}</option>)}
          </Select>
        </Field>
      </div>
    </div>
  )
}
