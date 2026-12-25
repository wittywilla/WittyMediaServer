// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The devices this profile can play on, live while something shows them.
import { useCallback, useEffect, useRef, useState } from 'react'
import { streamRemoteEvents, type RemoteDevice } from '../api/client.generated'
import { Failed } from '../api/http'
import { useSession } from '../session'
import { eventReader, withEvent } from './rules'

export type Devices = {
  /** Null until the first answer. */
  devices: RemoteDevice[] | null
  /** Why it can't be read now, while it tries again. */
  failed: unknown
  /** The server says this profile may not see them: nothing is shown, and it isn't asked again. */
  refused: boolean
  /** The server's clock, which a device's reports are timed by. */
  serverNow: () => number
}

/** `allowed`: whether this profile may play on other devices here; when not, the list is never asked for. */
export function useDevices(allowed: boolean): Devices {
  const { http } = useSession()
  const [devices, setDevices] = useState<RemoteDevice[] | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [refused, setRefused] = useState(false)
  const ahead = useRef(0)
  useEffect(() => {
    setRefused(false)
    if (!allowed) { setDevices(null); setFailed(null); return }
    const stop = new AbortController()
    let timer: ReturnType<typeof setTimeout> | undefined
    let wait = 1_500
    let now = new AbortController()
    const connect = async () => {
      timer = undefined
      const mine = now = new AbortController()
      try {
        const answer = await streamRemoteEvents(http, { signal: AbortSignal.any([stop.signal, mine.signal]), headers: { Accept: 'text/event-stream' } })
        const read = eventReader((event, data) => {
          if (event === 'snapshot') { wait = 1_500; setFailed(null); ahead.current = (data as { serverTimeMs: number }).serverTimeMs - Date.now() }
          setDevices((was) => withEvent(was, event, data))
        })
        const body = answer.body!.getReader()
        const text = new TextDecoder()
        for (let part = await body.read(); !part.done; part = await body.read()) read(text.decode(part.value, { stream: true }))
        // It ended without an error: the server went, and what is shown may be old until it answers again.
        if (!stop.signal.aborted && !mine.signal.aborted) setFailed(new Error('ended'))
      } catch (e) {
        if (mine.signal.aborted && !stop.signal.aborted) return
        if (!stop.signal.aborted && e instanceof Failed && e.status === 403) { setRefused(true); setDevices(null); setFailed(null); return }
        if (!stop.signal.aborted) setFailed(e)
      }
      if (stop.signal.aborted) return
      timer = setTimeout(() => void connect(), wait)
      wait = Math.min(wait * 2, 15_000)
    }
    // A phone that was locked or out of reach holds a dead stream: coming back, it asks afresh at once.
    let left = 0
    const again = () => { clearTimeout(timer); now.abort(); wait = 1_500; void connect() }
    const seen = () => {
      if (document.visibilityState === 'hidden') left = Date.now()
      else if (timer !== undefined || (left && Date.now() - left > 5_000)) { left = 0; again() }
    }
    document.addEventListener('visibilitychange', seen)
    window.addEventListener('online', again)
    void connect()
    return () => { stop.abort(); clearTimeout(timer); document.removeEventListener('visibilitychange', seen); window.removeEventListener('online', again) }
  }, [http, allowed])
  const serverNow = useCallback(() => Date.now() + ahead.current, [])
  return { devices, failed, refused, serverNow }
}
