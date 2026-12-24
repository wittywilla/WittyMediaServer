// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Keeps a media element with the room, looked at a few times a second: moved when far off, a little faster or slower
// when close, held when the room holds; says when it is ready; and moves the queue on at the end.
import { reportSyncState, type Playback, type SyncLimits, type SyncRoom } from '../api/client.generated'
import type { Http } from '../api/http'
import type { TitleClock } from '../player/party'
import { correct, maySeek, mayPlay, newSeekMemo, READY_WITHIN_S, roomPlace, seekAim, seekLanded } from './party'

const ADVANCE_AFTER_MS = 2_000, END_SLACK_S = 0.25, LOOK_MS = 250, SAY_EVERY_MS = 300

export type InStep = {
  http: Http
  room: () => SyncRoom
  limits: SyncLimits
  serverNow: () => number
  /** Whether nothing may sound before a press, and that the browser asked for one. */
  needsPress: () => boolean
  refused: () => void
  /** The next title, sent with the seq seen so that only the first of those who send it counts. */
  next: (seq: number) => void
}

/** `clock` is the title's own place, length and seek; without one the element's clock is the title's. */
export function keepInStep(v: HTMLVideoElement, playback: Playback, s: InStep, clock?: TitleClock): () => void {
  const at = () => (clock ? clock.place() : v.currentTime)
  const item = s.room().state.itemId
  const cheap = playback.method === 'direct'
  const memo = newSeekMemo()
  // Opening the stream is a seek in all but name: how long it takes is how far a late arrival lands behind.
  if (v.readyState < 3) memo.at = Date.now()
  let nudging = false, said = '', saidAt = 0, advancing = -1
  let advance: ReturnType<typeof setTimeout> | undefined
  const look = () => {
    const r = s.room()
    if (!mayPlay(r) || r.state.itemId !== item) { v.pause(); return }
    const length = clock ? clock.length() : v.duration
    const duration = Number.isFinite(length) && length > 0 ? length : (playback.runtimeMs ?? 0) / 1000
    const place = roomPlace(r.state, s.serverNow())
    const over = duration > 0 && (v.ended || place.at >= duration - END_SLACK_S)
    const now = Date.now()
    const live = { seeking: v.seeking, canPlay: v.readyState >= 3 }
    if (v.readyState > 0 && !over) {
      const landed = seekLanded(memo, now, live)
      const want = correct(at(), place.at, place.running, r.state.rate || 1, nudging, s.limits, cheap)
      nudging = landed && want.nudging
      v.playbackRate = landed ? want.rate : r.state.rate || 1
      if (want.seek !== undefined && maySeek(memo, now, want.seek, place.running, live, cheap)) { const aim = seekAim(memo, want.seek, place.running, duration); if (clock) clock.seek(aim); else v.currentTime = aim }
    }
    if (place.running && v.paused && !v.ended && !over && !s.needsPress()) {
      void v.play().catch((e: Error) => { if (e.name === 'NotAllowedError') s.refused() })
    } else if (!place.running && !v.paused) v.pause()
    // Past the end there is nothing to load, so nobody waits for it.
    const ready = !s.needsPress() && (over || (live.canPlay && !live.seeking && Math.abs(place.at - at()) < READY_WITHIN_S))
    const key = r.state.rev + (ready ? ':ready' : ':buffering')
    if (key !== said && now - saidAt > SAY_EVERY_MS) {
      said = key; saidAt = now
      void reportSyncState(s.http, r.id, { member: r.you, state: ready ? 'ready' : 'buffering', rev: r.state.rev }).catch(() => { said = '' })
    }
    if (over && r.canControl && !r.state.paused && r.state.index + 1 < r.queue.length && advancing !== r.state.index) {
      advancing = r.state.index
      const { seq, index } = r.state
      advance = setTimeout(() => { if (s.room().state.index === index) s.next(seq) }, ADVANCE_AFTER_MS)
    }
  }
  const id = setInterval(look, LOOK_MS)
  return () => { clearInterval(id); clearTimeout(advance) }
}
