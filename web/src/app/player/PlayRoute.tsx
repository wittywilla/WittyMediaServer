// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// /play/:item: a film, an episode, a video or music, full screen. A server page's play action comes here (`?from=start`
// to start over, `?at=` seconds to start at a time); the player stays with the host when someone goes elsewhere, as
// the bar in the corner. `?mini=1` starts it there at once: the player is held, and the app goes back to the page it
// came from.

import { useEffect, useRef } from 'react'
import { useLocation, useParams } from 'react-router-dom'
import { useSession } from '../session'
import { t } from '../../i18n'
import { serverStream } from '../../sdui/routes'
import { LoadFailed } from '../ui/parts'
import { playFromSearch, streamFromSearch } from './media'
import { listenSpec, moduleSpec } from '../listen/spec'
import { mediaSpec, streamSpec } from './mediaSpec'
import { usePlayerHost } from './PlayerHost'
import { musicSpec } from '../music/spec'

export default function PlayRoute() {
  const { item = '' } = useParams()
  const { search } = useLocation()
  const { http } = useSession()
  const host = usePlayerHost()
  const { atMs, mini } = playFromSearch(search)
  // Registered on every render: the host keeps the same player when it is the same title.
  useEffect(() => {
    if (!item) return
    // /play/now is the music player's own page: what is queued, as it is.
    host.register(item === 'now' ? musicSpec(http) : mediaSpec(http, item, atMs))
  })
  // In the corner from the start: once the host holds it, back to where the person was, with it playing.
  const docked = useRef(false)
  useEffect(() => {
    if (!mini || docked.current || host.playing?.id !== (item === 'now' ? 'queue' : item) || host.playing.docked) return
    docked.current = true
    host.dock()
  }, [mini, item, host])
  return null
}

/**
 * A stream's page (/stream/:url): a stream this server gives by address, played by the app's own player. An address
 * that isn't this server's (serverStream) plays nothing and says so.
 */
export function StreamRoute() {
  const { url: raw = '' } = useParams()
  const { search } = useLocation()
  const { http } = useSession()
  const host = usePlayerHost()
  const url = serverStream(raw)
  const { title, muted, mini } = streamFromSearch(search)
  useEffect(() => {
    if (!url) return
    // A station or a streamed episode plays in the listening player; anything else in the video player.
    host.register(listenSpec(http, url, title || undefined) ?? streamSpec(http, url, { ...(title ? { title } : {}), muted }))
  })
  const docked = useRef(false)
  useEffect(() => {
    if (!url || !mini || docked.current || host.playing?.id !== url || host.playing.docked) return
    docked.current = true
    host.dock()
  }, [url, mini, host])
  return url ? null : <LoadFailed what={title || t('Playing')} why={t('That isn’t something this server plays.')} />
}

/** Something a module plays in the app's own player (/play-module/:module?key= or ?item=). */
export function ModuleRoute() {
  const { module = '' } = useParams()
  const { search } = useLocation()
  const { http } = useSession()
  const host = usePlayerHost()
  const q = new URLSearchParams(search)
  const key = q.get('key') ?? undefined, item = q.get('item') ?? undefined
  useEffect(() => { if (module && (key || item)) host.register(moduleSpec(http, module, key ? { key } : { item: item! }, search)) })
  return key || item ? null : <LoadFailed what={t('Playing')} why={t('That isn’t something this server plays.')} />
}
