// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useRef } from 'react'
import { streamEventsPath, type EventKind, type ServerEvent } from './api/client.generated'
import { BASE } from './api/http'

// One live stream for the whole page, open only while something on it listens and someone may be looking. A browser has
// six connections to a server over plain HTTP, for all its tabs together, and a stream keeps one: held by pages that were
// left or tabs nobody looks at, they would run out, and nothing more would load.

type Listener = (event: ServerEvent) => void
const listeners = new Set<Listener>()
let stream: EventSource | null = null
// Closed because nobody is looking; what changed meanwhile isn't known.
let away = false
const HIDDEN_MS = 30_000
// A stream that begins without a place to go on from starts with "read everything again". At the page's own start all of
// it was asked for a moment ago, and asking twice makes every page open slower on a slow connection.
const FRESH_MS = 5_000

function open() {
  if (stream || !listeners.size || away) return
  // The browser connects again by itself, and says which event it saw last.
  stream = new EventSource(BASE + streamEventsPath())
  let fresh = performance.now() < FRESH_MS
  stream.onmessage = (message) => {
    const event = JSON.parse(message.data as string) as ServerEvent
    const first = fresh
    fresh = false
    if (first && event.kind === 'resync') return
    for (const listener of [...listeners]) listener(event)
  }
}

export function stopEvents() {
  stream?.close()
  stream = null
}

function leave() { away = true; stopEvents() }
function comeBack() {
  if (!away) return
  away = false
  open()
  for (const listener of [...listeners]) listener({ kind: 'resync' } as ServerEvent)
}
if (typeof window !== 'undefined') {
  let timer = 0
  // A browser may keep a page that was left, to go back to, with its connections open.
  window.addEventListener('pagehide', leave)
  window.addEventListener('pageshow', (e) => { if (e.persisted) comeBack() })
  document.addEventListener('visibilitychange', () => {
    window.clearTimeout(timer)
    if (document.hidden) timer = window.setTimeout(leave, HIDDEN_MS)
    else comeBack()
  })
}

/**
 * Calls `changed` when the server says one of these kinds of thing changed. After a gap the server asks for everything
 * to be read again, and that counts as a change of every kind.
 */
export function useChanges(kinds: EventKind[], changed: () => void) {
  const now = useRef(changed)
  now.current = changed
  const key = kinds.join(' ')
  useEffect(() => {
    const wanted = key.split(' ')
    const listener: Listener = (event) => { if (event.kind === 'resync' || wanted.includes(event.kind)) now.current() }
    listeners.add(listener)
    open()
    return () => { listeners.delete(listener); if (!listeners.size) stopEvents() }
  }, [key])
}
