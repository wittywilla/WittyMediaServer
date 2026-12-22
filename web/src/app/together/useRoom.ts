// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A seat kept: the room's stream (which also tells the server this member is there), the heartbeat, and the server's clock.
import { useCallback, useEffect, useRef, useState } from 'react'
import { pingSyncRoom, streamSyncRoom, type SyncLimits, type SyncRoom } from '../api/client.generated'
import { Failed } from '../api/http'
import { eventReader } from '../remote/rules'
import { useSession } from '../session'
import { bestOffset, pingSample } from './party'
import { closedWhy, partyWhy } from './seat'

export function useRoom(first: SyncRoom, limits: Pick<SyncLimits, 'pingEverySec'>) {
  const { http } = useSession()
  const [room, setRoom] = useState(first)
  /** Why this member is out of the room; "" while in it. */
  const [over, setOver] = useState('')
  const [lost, setLost] = useState(false)
  const offset = useRef(first.serverTimeMs - Date.now())
  const id = first.id, member = first.you
  // An answer and the stream race: the older state is left out.
  const take = useCallback((r: SyncRoom) => setRoom((was) => (r.state.rev < was.state.rev ? was : r)), [])

  useEffect(() => {
    if (over) return
    const stop = new AbortController()
    let timer: ReturnType<typeof setTimeout> | undefined
    let wait = 1_000
    const connect = async () => {
      let done = ''
      try {
        const answer = await streamSyncRoom(http, id, { member }, { signal: stop.signal, headers: { Accept: 'text/event-stream' } })
        const read = eventReader((event, data) => {
          if (event === 'room') { wait = 1_000; setLost(false); setRoom(data as SyncRoom) }
          else if (event === 'closed') {
            const reason = (data as { reason?: string }).reason ?? ''
            // A server that is stopping may be back: the seat is asked for again.
            if (reason !== 'server-stopping') done = closedWhy(reason)
          }
        })
        const body = answer.body!.getReader()
        const text = new TextDecoder()
        for (let part = await body.read(); !part.done; part = await body.read()) read(text.decode(part.value, { stream: true }))
      } catch (e) {
        const status = e instanceof Failed ? e.status : 0
        if (status === 401 || status === 403 || status === 404) done = partyWhy(e)
      }
      if (stop.signal.aborted) return
      if (done) { setOver(done); return }
      setLost(true)
      timer = setTimeout(() => void connect(), wait)
      wait = Math.min(wait * 2, 15_000)
    }
    void connect()
    return () => { stop.abort(); clearTimeout(timer) }
  }, [http, id, member, over])

  useEffect(() => {
    if (over) return
    let on = true
    let timer: ReturnType<typeof setTimeout> | undefined
    let rttMs: number | undefined
    const samples: { offset: number; rtt: number }[] = []
    let n = 0
    const ping = async () => {
      try {
        const pong = await pingSyncRoom(http, id, { member, t0: Date.now(), ...(rttMs === undefined ? {} : { rttMs }) })
        const sample = pingSample(pong, Date.now())
        rttMs = sample.rtt
        samples.push(sample)
        if (samples.length > 10) samples.shift()
        offset.current = bestOffset(samples, offset.current)
      } catch { /* the stream says when the seat is gone */ }
      // Five quick ones to settle the clock, then as often as the server asks.
      if (on) timer = setTimeout(() => void ping(), ++n < 5 ? 300 : Math.max(1, limits.pingEverySec) * 1000)
    }
    void ping()
    return () => { on = false; clearTimeout(timer) }
  }, [http, id, member, over, limits.pingEverySec])

  const serverNow = useCallback(() => Date.now() + offset.current, [])
  return { room, take, over, lost, serverNow }
}
