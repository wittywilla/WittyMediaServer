// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// "What did they say?": back 10 seconds, with subtitles on where the title has any, until playback passes where it
// was; then subtitles are as they were.

import { useEffect, useRef } from 'react'
import type { Playback, Track } from '../../api/client.generated'

const BACK_S = 10

/** The subtitles to turn on: in the language being heard where there are some, drawn by the player before burned in. */
export function saidTrack(subtitles: Track[], heard: string | undefined): Track | undefined {
  const score = (s: Track) => (s.forced ? 0 : 4) + (heard && s.language === heard ? 2 : 0) + (s.url ? 1 : 0)
  return [...subtitles].sort((a, b) => score(b) - score(a))[0]
}

type Held = { until: number; track: Track | null; began: boolean }

export function useWhatSaid(o: {
  playing: string
  playback: Playback | null
  /** The subtitle track the player draws, if it draws one. */
  shownSub: number | null
  setShownSub: (index: number | null) => void
  now: number
  here: () => number
  seek: (to: number) => void
  /** Asks the server for the title again from a place in milliseconds, with these tracks. */
  restart: (positionMs: number, chosen: { audioTrack?: number; subtitleTrack?: number }) => void
}) {
  const held = useRef<Held | null>(null)
  const p = o.playback
  const available = !!p && p.hasVideo
  useEffect(() => { held.current = null }, [o.playing])
  // A new answer from the server starts with its own subtitles: ours go back on.
  useEffect(() => { const t = held.current?.track; if (t?.url) o.setShownSub(t.index) }, [p]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    const h = held.current
    if (!h) return
    if (o.now < h.until - 1) { h.began = true; return }
    if (!h.began || o.now < h.until) return
    held.current = null
    if (!h.track) return
    if (h.track.url) o.setShownSub(null)
    else o.restart(Math.round(o.now * 1000), { audioTrack: p?.audioTrack })
  }, [o.now]) // eslint-disable-line react-hooks/exhaustive-deps
  const ask = () => {
    if (!p || !available) return
    const at = o.here()
    const to = Math.max(0, at - BACK_S)
    // Asked again before it got back: go back further, and still end at the first place.
    const before = held.current
    if (before) { before.until = Math.max(before.until, at); o.seek(to); return }
    const on = o.shownSub !== null || p.subtitleTrack !== undefined
    const audio = p.audioTracks.find((a) => a.index === p.audioTrack) ?? p.audioTracks.find((a) => a.default) ?? p.audioTracks[0]
    // Right at the start there is no way back to pass, so nothing is switched on that would stay.
    const track = on || at < 2 ? null : saidTrack(p.subtitleTracks, audio?.language) ?? null
    held.current = { until: at, track, began: false }
    if (track && !track.url) { o.restart(Math.round(to * 1000), { audioTrack: p.audioTrack, subtitleTrack: track.index }); return }
    if (track) o.setShownSub(track.index)
    o.seek(to)
  }
  /** The person chose subtitles themself: theirs stay. */
  const forget = () => { held.current = null }
  return { available, ask, forget }
}
