// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The sound tracks and subtitles a module's stream names itself (a live channel's): read from hls.js, chosen there with
// no new request, and the language last chosen put on again on the next channel.

import { useCallback, useEffect, useRef, useState } from 'react'

type Named = { name?: string; lang?: string }
export type TrackSource = {
  audioTracks: Named[]; audioTrack: number; subtitleTracks: Named[]; subtitleTrack: number; subtitleDisplay: boolean
  on: (event: string, f: (event?: string, data?: { url?: string }) => void) => void
}
/** A track as hls.js lists it: its place there, its language, its own name when that is more than the language. */
export type StreamTrack = { index: number; language: string; title: string; on: boolean }

const AUDIO = 'wms.live.audioLang', SUBTITLES = 'wms.live.subtitleLang'
const kept = (key: string) => { try { return localStorage.getItem(key) ?? '' } catch { return '' } }
const keep = (key: string, lang: string) => { try { if (lang) localStorage.setItem(key, lang); else localStorage.removeItem(key) } catch { /* private window */ } }

/** What the unnamed track of subtitles is kept as: on, in no language in particular. */
const ANY = 'x'

/** A live channel's address, saying which language subtitles are kept on in so that it is offered at once. */
export function namedTracks(url: string): string {
  const want = kept(SUBTITLES)
  return want && want !== ANY && url.includes('?') ? `${url}&subtitles=${encodeURIComponent(want)}` : url
}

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
  const words = useRef('')
  const follow = useCallback((h: TrackSource | null) => {
    held.current = h
    words.current = ''
    setTracks(NONE)
    if (!h) return
    const after = (key: string | null, list: () => Named[], put: (i: number) => void) => () => {
      if (held.current !== h) return
      const want = key ? kept(key) : ''
      const i = want ? list().findIndex((t) => t.lang === want) : -1
      if (i >= 0) put(i)
      read()
    }
    // The stream's own folder, after whatever sent the player there: what is on has words or not is asked beside it.
    h.on('hlsManifestLoaded', (_, data) => { if (held.current === h) words.current = data?.url?.replace(/[^/]*(\?.*)?$/, 'subtitles.json') ?? '' })
    h.on('hlsAudioTracksUpdated', after(AUDIO, () => h.audioTracks, (i) => { h.audioTrack = i }))
    // Subtitles stay on from programme to programme and channel to channel: the language chosen, or else whatever is there.
    h.on('hlsSubtitleTracksUpdated', () => {
      if (held.current !== h) return
      const want = kept(SUBTITLES)
      if (want && h.subtitleTracks.length) {
        // After hls.js has made the picture's own track list, or it takes the choice back.
        setTimeout(() => {
          if (held.current !== h) return
          h.subtitleDisplay = true
          h.subtitleTrack = Math.max(0, h.subtitleTracks.findIndex((t) => (t.lang ?? ANY) === want))
          read()
        }, 500)
      }
      read()
    })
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
    keep(SUBTITLES, index === null ? '' : h.subtitleTracks[index]?.lang || ANY)
    h.subtitleDisplay = index !== null
    h.subtitleTrack = index ?? -1
    read()
  }, [read])
  // Whether the programme on now has no subtitles at all, asked now and then while a channel plays.
  const [silent, setSilent] = useState(false)
  const offers = tracks.subtitles.length > 0
  useEffect(() => {
    if (!offers) return
    const ask = () => {
      if (!words.current) return
      fetch(words.current, { credentials: 'same-origin' }).then((r) => (r.ok ? r.json() as Promise<{ now?: string[] }> : null))
        .then((a) => { if (a) setSilent(a.now?.length === 0) }).catch(() => {})
    }
    const first = setTimeout(ask, 1000)
    const every = setInterval(ask, 10_000)
    return () => { clearTimeout(first); clearInterval(every); setSilent(false) }
  }, [offers])
  return { ...tracks, silent, follow, chooseAudio, chooseSubtitle }
}
