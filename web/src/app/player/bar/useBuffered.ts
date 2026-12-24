// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// How far the video has loaded past where it plays, in the element's own seconds, for the timeline's lighter part.
import { useEffect, useState, type RefObject } from 'react'

export function useBuffered(video: RefObject<HTMLVideoElement | null>, key: unknown): number {
  const [buffered, set] = useState(0)
  useEffect(() => {
    const v = video.current
    if (!v) return
    const upd = () => {
      let end = 0
      try { for (let i = 0; i < v.buffered.length; i++) if (v.buffered.start(i) <= v.currentTime + 1) end = Math.max(end, v.buffered.end(i)) } catch { /* nothing loaded */ }
      set(end)
    }
    const ev = ['progress', 'timeupdate', 'seeked', 'loadedmetadata']
    ev.forEach((e) => v.addEventListener(e, upd))
    upd()
    return () => ev.forEach((e) => v.removeEventListener(e, upd))
  }, [video, key])
  return buffered
}
