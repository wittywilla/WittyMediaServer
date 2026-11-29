// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The lock screen, a headset's buttons, a watch and a keyboard's media keys, for a video or a live channel: what is
// playing (title, a line under it, its picture) and what the buttons do. Music has its own in audio/player.tsx.
import { useEffect, useRef } from 'react'
import { positionState } from './sessionState'

export type SessionInfo = {
  title: string
  // The line under the title: the show and episode, or the channel.
  line?: string
  // Pictures of what plays, by width in pixels.
  artwork?: { src: string; size: number }[]
  // Where it is and how long it is, in seconds. Left out for live TV, which has no length.
  position?: () => number
  duration?: number
  seekTo?: (sec: number) => void
  seekBy?: (sec: number) => void
  next?: (() => void) | null
  previous?: (() => void) | null
}

export function useMediaSession(video: React.RefObject<HTMLVideoElement | null>, info: SessionInfo | null) {
  const ref = useRef(info)
  ref.current = info
  const art = info?.artwork?.map((a) => a.src).join(' ') || ''
  useEffect(() => {
    const ms = typeof navigator !== 'undefined' ? navigator.mediaSession : undefined
    if (!ms || !info || typeof MediaMetadata === 'undefined') return
    ms.metadata = new MediaMetadata({ title: info.title, artist: info.line || '', artwork: (info.artwork || []).map((a) => ({ src: new URL(a.src, location.href).href, sizes: `${a.size}x${a.size}` })) })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [info?.title, info?.line, art])
  const has = !!info, canSeek = !!info?.seekTo, canStep = !!info?.seekBy, hasNext = !!info?.next, hasPrev = !!info?.previous
  useEffect(() => {
    const ms = typeof navigator !== 'undefined' ? navigator.mediaSession : undefined
    if (!ms || !has) return
    const v = () => video.current
    const h: [MediaSessionAction, MediaSessionActionHandler | null][] = [
      ['play', () => { void v()?.play().catch(() => {}) }], ['pause', () => v()?.pause()],
      ['seekto', canSeek ? (d) => { if (d.seekTime != null) ref.current?.seekTo?.(d.seekTime) } : null],
      ['seekbackward', canStep ? (d) => ref.current?.seekBy?.(-(d.seekOffset || 10)) : null],
      ['seekforward', canStep ? (d) => ref.current?.seekBy?.(d.seekOffset || 10) : null],
      ['nexttrack', hasNext ? () => ref.current?.next?.() : null], ['previoustrack', hasPrev ? () => ref.current?.previous?.() : null],
    ]
    for (const [a, f] of h) { try { ms.setActionHandler(a, f) } catch { /* an action this browser doesn't have */ } }
    return () => {
      for (const [a] of h) { try { ms.setActionHandler(a, null) } catch { /* as above */ } }
      ms.metadata = null
      ms.playbackState = 'none'
    }
  }, [video, has, canSeek, canStep, hasNext, hasPrev])
  // Playing or paused, and the place, told when either changes (the system counts on by itself between).
  useEffect(() => {
    const ms = typeof navigator !== 'undefined' ? navigator.mediaSession : undefined
    const el = video.current
    if (!ms || !el || !has) return
    const tell = () => {
      ms.playbackState = el.paused ? 'paused' : 'playing'
      const i = ref.current
      const st = i?.position && i.duration ? positionState(i.position(), i.duration, el.playbackRate) : null
      if (st && ms.setPositionState) { try { ms.setPositionState(st) } catch { /* it refuses numbers it doesn't like */ } }
    }
    const ev = ['play', 'pause', 'seeked', 'ratechange', 'loadedmetadata', 'durationchange']
    ev.forEach((e) => el.addEventListener(e, tell))
    tell()
    return () => ev.forEach((e) => el.removeEventListener(e, tell))
  }, [video, has, info?.duration])
}
