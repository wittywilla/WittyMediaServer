// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The canvas itself: a silent video looping as decoration. It never takes focus, a screen reader never hears of it,
// and what is behind it stays until it is really playing, and again if it can't. It is only loaded while it would be
// seen, and only one is ever decoded at a time.
import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { getCanvasFilePath, type Canvas, type ItemCanvas } from '../api/client.generated'
import { BASE } from '../api/http'
import { useTabHidden } from './useCanvas'
import './canvas.css'

// The one decoder: the newest that wants it has it.
const wanting: object[] = []
const watchers = new Set<() => void>()
const tell = () => watchers.forEach((f) => f())
const watch = (f: () => void) => { watchers.add(f); return () => { watchers.delete(f) } }
function useOnlyOne(wants: boolean) {
  const me = useRef({})
  useEffect(() => {
    if (!wants) return
    const mine = me.current
    wanting.push(mine)
    tell()
    return () => { wanting.splice(wanting.indexOf(mine), 1); tell() }
  }, [wants])
  return useSyncExternalStore(watch, () => wanting[wanting.length - 1] === me.current) && wants
}

export const canvasSrc = (itemId: string, stamp = 0) => BASE + getCanvasFilePath(itemId) + (stamp ? '#' + stamp : '')

/** small: the server's ready copy, already cut to the part that loops. The clip itself is played when that fails. */
export function CanvasVideo({ itemId, info, small, stamp = 0, paused, className }: { itemId: string; info: Canvas; small?: ItemCanvas; stamp?: number; paused?: boolean; className?: string }) {
  const box = useRef<HTMLDivElement>(null)
  const video = useRef<HTMLVideoElement>(null)
  const [onScreen, setOnScreen] = useState(false)
  const [showing, setShowing] = useState(false)
  const [broken, setBroken] = useState('')
  // Another address with the same id is the same clip: the first one stays, so it goes on from song to song.
  const kept = useRef<{ id: string; url: string } | null>(null)
  const id = small?.url ? small.id + '#' + stamp : ''
  if (id && kept.current?.id !== id) kept.current = { id, url: small!.url! }
  const ready = id && kept.current && broken !== kept.current.url ? kept.current.url : ''
  const src = ready || canvasSrc(itemId, stamp)
  const hidden = useTabHidden()
  const mine = useOnlyOne(info.available && !info.refused && broken !== src && onScreen && !hidden)

  useEffect(() => {
    const el = box.current
    if (!el || typeof IntersectionObserver === 'undefined') { setOnScreen(true); return }
    const io = new IntersectionObserver((entries) => setOnScreen(entries.some((e) => e.isIntersecting)), { rootMargin: '80px' })
    io.observe(el)
    return () => io.disconnect()
  }, [])

  // A chosen part of the clip goes round and round, to the frame.
  const from = ready ? 0 : (info.loopStartMs ?? 0) / 1000, to = ready ? 0 : (info.loopEndMs ?? 0) / 1000
  useEffect(() => {
    const v = video.current
    if (!v) return
    let frame = 0
    const check = () => { if (to > from && (v.currentTime >= to || v.currentTime < from - 0.2)) v.currentTime = from }
    const each = () => { check(); frame = v.requestVideoFrameCallback(each) }
    const begin = () => { if (to > from) v.currentTime = from }
    v.addEventListener('loadedmetadata', begin)
    if (to > from) { if ('requestVideoFrameCallback' in v) each(); else (v as HTMLVideoElement).addEventListener('timeupdate', check) }
    return () => { v.removeEventListener('loadedmetadata', begin); v.removeEventListener('timeupdate', check); if (frame) v.cancelVideoFrameCallback(frame) }
  }, [from, to, mine, src])
  useEffect(() => {
    const v = video.current
    if (!v) { setShowing(false); return }
    // Silent before it starts: a browser only lets a video start by itself when it is.
    v.muted = true
    if (paused) v.pause()
    else void v.play().catch(() => { /* it waits for a press: the still stays */ })
    // Leaving stops the download too, which removing the element doesn't always do.
    return () => { if (!v.isConnected) { v.removeAttribute('src'); v.load() } }
  }, [paused, mine, src])

  return (
    <div className={'cv-loop' + (showing && mine ? ' on' : '') + (className ? ' ' + className : '')} ref={box} aria-hidden="true">
      {mine && <video ref={video} key={src} src={src} muted loop playsInline preload="auto" crossOrigin="use-credentials" tabIndex={-1} disablePictureInPicture disableRemotePlayback
        onLoadedData={() => setShowing(true)} onError={() => { setShowing(false); setBroken(src) }} />}
    </div>
  )
}
