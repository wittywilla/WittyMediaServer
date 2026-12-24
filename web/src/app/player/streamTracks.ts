// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The sound tracks and subtitles a module's stream names itself (a live channel's): read from hls.js, chosen there with
// no new request, and the language last chosen put on again on the next channel.

import { useCallback, useRef, useState } from 'react'

type Named = { name?: string; lang?: string }
export type TrackSource = {
  audioTracks: Named[]; audioTrack: number; subtitleTracks: Named[]; subtitleTrack: number; subtitleDisplay: boolean
  on: (event: string, f: () => void) => void
}
/** A track as hls.js lists it: its place there, its language, its own name when that is more than the language. */
export type StreamTrack = { index: number; language: string; title: string; on: boolean }

const AUDIO = 'wms.live.audioLang', SUBTITLES = 'wms.live.subtitleLang'
const kept = (key: string) => { try { return localStorage.getItem(key) ?? '' } catch { return '' } }
const keep = (key: string, lang: string) => { try { if (lang) localStorage.setItem(key, lang); else localStorage.removeItem(key) } catch { /* private window */ } }

const listed = (tracks: Named[], on: number): StreamTrack[] =>
  tracks.map((t, index) => ({ index, language: t.lang ?? '', title: t.name && t.name !== t.lang ? t.name : '', on: index === on }))

const NONE: { audio: StreamTrack[]; subtitles: StreamTrack[] } = { audio: [], subtitles: [] }

export function useStreamTracks() {
  const held = useRef<TrackSource | null>(null)
  const [tracks, setTracks] = useState(NONE)
  const read = useCallback(() => {
    const h = held.current
    setTracks(h ? { audio: listed(h.audioTracks, h.audioTrack), subtitles: listed(h.subtitleTracks, h.subtitleDisplay ? h.subtitleTrack : -1) } : NONE)
  }, [])
  /** Follows a new player, or none. */
  const follow = useCallback((h: TrackSource | null) => {
    held.current = h
    setTracks(NONE)
    if (!h) return
    const after = (key: string | null, list: () => Named[], put: (i: number) => void) => () => {
      if (held.current !== h) return
      const want = key ? kept(key) : ''
      const i = want ? list().findIndex((t) => t.lang === want) : -1
      if (i >= 0) put(i)
      read()
    }
    h.on('hlsAudioTracksUpdated', after(AUDIO, () => h.audioTracks, (i) => { h.audioTrack = i }))
    h.on('hlsSubtitleTracksUpdated', after(SUBTITLES, () => h.subtitleTracks, (i) => { h.subtitleTrack = i; h.subtitleDisplay = true }))
    h.on('hlsAudioTrackSwitched', after(null, () => [], () => {}))
    h.on('hlsSubtitleTrackSwitch', after(null, () => [], () => {}))
  }, [read])
  const chooseAudio = useCallback((index: number) => {
    const h = held.current
    if (!h) return
    keep(AUDIO, h.audioTracks[index]?.lang ?? '')
    h.audioTrack = index
    read()
  }, [read])
  const chooseSubtitle = useCallback((index: number | null) => {
    const h = held.current
    if (!h) return
    keep(SUBTITLES, index === null ? '' : h.subtitleTracks[index]?.lang ?? '')
    h.subtitleDisplay = index !== null
    h.subtitleTrack = index ?? -1
    read()
  }, [read])
  return { ...tracks, follow, chooseAudio, chooseSubtitle }
}
