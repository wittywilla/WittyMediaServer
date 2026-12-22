// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The devices this profile can play on, live while something shows them.
import { useCallback, useEffect, useRef, useState } from 'react'
import { streamRemoteEvents, type RemoteDevice } from '../api/client.generated'
import { useSession } from '../session'
import { eventReader, withEvent } from './rules'

export type Devices = {
  /** Null until the first answer. */
  devices: RemoteDevice[] | null
  /** Why it can't be read now, while it tries again. */
  failed: unknown
  /** The server's clock, which a device's reports are timed by. */
  serverNow: () => number
}

export function useDevices(): Devices {
  const { http } = useSession()
  const [devices, setDevices] = useState<RemoteDevice[] | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const ahead = useRef(0)
  useEffect(() => {
    const stop = new AbortController()
    let timer: ReturnType<typeof setTimeout> | undefined
    let wait = 1_500
    const connect = async () => {
      try {
        const answer = await streamRemoteEvents(http, { signal: stop.signal, headers: { Accept: 'text/event-stream' } })
        const read = eventReader((event, data) => {
          if (event === 'snapshot') { wait = 1_500; setFailed(null); ahead.current = (data as { serverTimeMs: number }).serverTimeMs - Date.now() }
          setDevices((was) => withEvent(was, event, data))
        })
        const body = answer.body!.getReader()
        const text = new TextDecoder()
        for (let part = await body.read(); !part.done; part = await body.read()) read(text.decode(part.value, { stream: true }))
      } catch (e) { if (!stop.signal.aborted) setFailed(e) }
      if (stop.signal.aborted) return
      timer = setTimeout(() => void connect(), wait)
      wait = Math.min(wait * 2, 15_000)
    }
    void connect()
    return () => { stop.abort(); clearTimeout(timer) }
  }, [http])
  const serverNow = useCallback(() => Date.now() + ahead.current, [])
  return { devices, failed, serverNow }
}
