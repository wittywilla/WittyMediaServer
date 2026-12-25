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

export function useTvLook(path: string): void {
  const look = useSyncExternalStore((f) => { heard.add(f); return () => heard.delete(f) }, read)
  const inTv = useRef(false)
  if (path === '/tv' || path.startsWith('/tv/')) inTv.current = true
  else if (!path.startsWith('/play')) inTv.current = false
  const worn = inTv.current ? look : ''
  useEffect(() => {
    const el = document.documentElement
    if (worn) el.dataset.tvLook = worn
    else delete el.dataset.tvLook
  }, [worn])
}
