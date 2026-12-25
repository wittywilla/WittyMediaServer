// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useSyncExternalStore } from 'react'
import { tvClientOf, type TvClient } from './levels'
import { loadTvStyles } from './styles'

// TV mode: the website laid out and driven like the Apple TV and Android TV apps (docs/plans/TV-MODE.md).
// It's per device, kept in this browser. `?tv=1` in the address turns it on and `?tv=0` off, for a TV
// browser with no easy way to reach Settings; the desktop app's --tv and Plasma Bigscreen send `?tv=1`.

const KEY = 'wms.tvmode'

let on = false
let wanted = false
const listeners = new Set<() => void>()

function stored(): boolean {
  try {
    return localStorage.getItem(KEY) === '1'
  } catch { return false }
}

function apply(next: boolean) {
  on = next
  const html = document.documentElement
  // ten-foot: the larger type and stronger focus every page already has for across the room.
  html.classList.toggle('tv-mode', next)
  html.classList.toggle('ten-foot', next)
  if (next) html.classList.add('using-controller')
  else html.classList.remove('using-controller')
  listeners.forEach((l) => l())
}

export const getTvMode = (): boolean => on

export function setTvMode(next: boolean) {
  try { localStorage.setItem(KEY, next ? '1' : '0') } catch { /* for this visit only */ }
  wanted = next
  // Turning it on waits for its stylesheet, so no page is drawn half in it. The last word wins.
  if (next) void loadTvStyles().then(() => { if (wanted) apply(true) })
  else apply(false)
}

// What kind of client this is, as the apps say with ?client=tv (Android TV, Plasma Bigscreen) or
// ?client=desktop: kept on this device, since the address carries it only on the first page.
const CLIENT_KEY = 'wms.tvclient'
// Set when someone left TV mode to change something, so the page can offer the way back.
const RETURN_KEY = 'wms.tvmode.return'

function storedClient(): string | null {
  try { return localStorage.getItem(CLIENT_KEY) } catch { return null }
}

// tvClient: whether TV mode here is a TV device's, with nowhere else to go, or a computer's (levels.ts).
export function tvClient(): TvClient {
  const shell = typeof (window as unknown as { wittyClient?: { moonlight?: unknown } }).wittyClient?.moonlight === 'object'
  return tvClientOf({ client: storedClient(), ua: navigator.userAgent, shell })
}

// leaveTvMode: the normal layout, at this same page, with the way back offered there.
export function leaveTvMode() {
  try { sessionStorage.setItem(RETURN_KEY, '1') } catch { /* the Appearance switch still brings it back */ }
  setTvMode(false)
}
export function backToTvMode() {
  try { sessionStorage.removeItem(RETURN_KEY) } catch { /* nothing kept */ }
  setTvMode(true)
}
export function cameFromTvMode(): boolean {
  try { return sessionStorage.getItem(RETURN_KEY) === '1' } catch { return false }
}
export function forgetTvReturn() {
  try { sessionStorage.removeItem(RETURN_KEY) } catch { /* nothing kept */ }
}

// installTvMode: resolves when the first page can be drawn, which in TV mode is once its stylesheet is here.
export function installTvMode(): Promise<void> {
  const client = new URLSearchParams(location.search).get('client')
  if (client === 'tv' || client === 'desktop') { try { localStorage.setItem(CLIENT_KEY, client) } catch { /* for this visit */ } }
  const asked = new URLSearchParams(location.search).get('tv')
  if (asked === '1' || asked === '0') { try { localStorage.setItem(KEY, asked) } catch { /* for this visit only */ } }
  if (asked !== '1' && (asked === '0' || !stored())) return Promise.resolve()
  // On at once, for what reads it before the first page (where the focus starts, what the server is asked for).
  wanted = true
  apply(true)
  return loadTvStyles()
}

const subscribe = (l: () => void) => { listeners.add(l); return () => { listeners.delete(l) } }

export function useTvMode(): boolean {
  return useSyncExternalStore(subscribe, getTvMode)
}
