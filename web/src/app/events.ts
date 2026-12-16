// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useRef } from 'react'
import { streamEventsPath, type EventKind, type ServerEvent } from './api/client.generated'
import { BASE } from './api/http'

// One live stream for the whole page, open only while something on it listens. A session may hold just a few.

type Listener = (event: ServerEvent) => void
const listeners = new Set<Listener>()
let stream: EventSource | null = null

function open() {
  if (stream || !listeners.size) return
  // The browser connects again by itself, and says which event it saw last.
  stream = new EventSource(BASE + streamEventsPath())
  stream.onmessage = (message) => {
    const event = JSON.parse(message.data as string) as ServerEvent
    for (const listener of [...listeners]) listener(event)
  }
}

export function stopEvents() {
  stream?.close()
  stream = null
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
