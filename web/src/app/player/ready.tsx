// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What pressing Play needs, fetched before it is pressed: the player's page, the player, hls.js where this browser needs
// it, and the account's own streaming choices. A title's page asks for it once it is idle, and a press asks at once, so
// they come together and not one after another.

import { lazy, useState, type ComponentType } from 'react'
import type { Http } from '../api/http'
import { ownHlsWhole } from './media'

/**
 * A part of the app in a file of its own, as lazy() makes one, that can also be fetched early. One that is here already
 * is drawn at once: lazy() would show the waiting mark first even then, and React keeps that up for 300 ms.
 */
export function early<P extends object>(load: () => Promise<{ default: ComponentType<P> }>) {
  let here: ComponentType<P> | undefined
  let asked: Promise<{ default: ComponentType<P> }> | undefined
  const fetch = () => (asked ??= load().then((m) => { here = m.default; return m }, (e: unknown) => { asked = undefined; throw e }))
  const Later = lazy(fetch) as unknown as ComponentType<P>
  // Chosen once for each place it is drawn: the other one later would be another component, and start it anew.
  function Part(props: P) {
    const [Drawn] = useState<ComponentType<P>>(() => here ?? Later)
    return <Drawn {...props} />
  }
  return Object.assign(Part, { fetch })
}

export const PlayRoute = early(() => import('./PlayRoute'))
export const MediaPlayer = early(() => import('./MediaPlayer'))

export const loadHls = () => import('hls.js')
/** Whether the browser's own HLS is a whole player (ownHlsWhole), so hls.js isn't needed for the server's streams. */
export const playsHls = (v: HTMLVideoElement) => !!v.canPlayType('application/vnd.apple.mpegurl') && ownHlsWhole()

// Their Play opens a page of another sort.
const ELSEWHERE = ['book', 'comic', 'audiobook', 'photo', 'game']
const PICTURES = ['movie', 'episode', 'show', 'season', 'video']
/** Fetches hls.js for a title with a picture. Sound is played without it. */
export function hlsSoon(kind: string | undefined) {
  if (kind && PICTURES.includes(kind) && !playsHls(document.createElement('video'))) loadHls().catch(() => {})
}

/** Fetches what playing a title of this kind takes. What fails is asked for again when it is needed. */
export function playerSoon(http: Http, kind?: string) {
  if (kind && ELSEWHERE.includes(kind)) return
  PlayRoute.fetch().catch(() => {})
  MediaPlayer.fetch().catch(() => {})
  hlsSoon(kind)
  import('./streaming').then((m) => m.myStreaming(http)).catch(() => {})
}

/** The same once the page has nothing else to do; not for someone who asked their browser to save data. Undone by the function it returns. */
export function playerWhenIdle(run: () => void): () => void {
  if ((navigator as { connection?: { saveData?: boolean } }).connection?.saveData) return () => {}
  // Safari has no requestIdleCallback.
  if (typeof window.requestIdleCallback !== 'function') { const id = window.setTimeout(run, 800); return () => window.clearTimeout(id) }
  const id = window.requestIdleCallback(run, { timeout: 2000 })
  return () => window.cancelIdleCallback(id)
}
