// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Live TV's theme on the whole page: its pages under the top bar, and a recording played from them. The guide and the
// channel player say which theme is in use; this device keeps it, so Recordings wears it when opened first.

import { useEffect, useRef, useSyncExternalStore } from 'react'
import './tvLook.css'

const KEY = 'tvLook'
const heard = new Set<() => void>()
const read = () => { try { return localStorage.getItem(KEY) ?? '' } catch { return '' } }

export function keepTvLook(look: string): void {
  if (read() === look) return
  try { localStorage.setItem(KEY, look) } catch { return }
  for (const f of heard) f()
}

// A guide on screen wears the look whatever its page's address is (the menu may lead to it by the page's own).
let guides = 0
export function guideShown(): () => void {
  guides++
  for (const f of heard) f()
  return () => { guides--; for (const f of heard) f() }
}

export function useTvLook(path: string): void {
  const hear = (f: () => void) => { heard.add(f); return () => { heard.delete(f) } }
  const look = useSyncExternalStore(hear, read)
  const guide = useSyncExternalStore(hear, () => guides > 0)
  const inTv = useRef(false)
  if (path === '/tv' || path.startsWith('/tv/')) inTv.current = true
  else if (!path.startsWith('/play')) inTv.current = false
  const worn = inTv.current || guide ? look : ''
  useEffect(() => {
    const el = document.documentElement
    if (worn) el.dataset.tvLook = worn
    else delete el.dataset.tvLook
  }, [worn])
}
