// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A live channel's graphics over its picture: lower thirds, corner panels, Up next. The module decides what and when
// (GET /api/v2/modules/{module}/overlays?key=); this asks and draws. A module without the route has none.

import { useEffect, useRef, useState } from 'react'
import type { Http } from '../../api/http'
import { announce } from '../../../announce'
import { drawGraphic, type Drawing } from './draw.js'
import { nextChange, read, upAt, type Answer } from './schedule'
import './graphics.css'

export default function ChannelGraphics({ http, module, channel, behind, captions, hidden }: {
  http: Http; module: string; channel: string
  /** Seconds the picture is behind the live point. */
  behind: () => number
  captions: boolean
  /** The player's own panels are up, or it is small: they win. */
  hidden: boolean
}) {
  const stage = useRef<HTMLDivElement>(null)
  const drawn = useRef(new Map<string, Drawing>())
  const said = useRef(new Set<string>())
  const [answer, setAnswer] = useState<{ a: Answer; off: number } | null>(null)

  useEffect(() => {
    let gone = false
    let timer = 0
    const ask = () => {
      http.json<unknown>('GET', `/modules/${encodeURIComponent(module)}/overlays?key=${encodeURIComponent(channel)}`).then((value) => {
        const a = read(value)
        if (gone || !a) return
        setAnswer({ a, off: a.serverTime - Date.now() / 1000 })
        timer = window.setTimeout(ask, Math.max(5, Math.min(10, (a.again ?? a.serverTime + 10) - a.serverTime)) * 1000)
      }, (e: { status?: number }) => {
        // Not there at all: this module has no graphics.
        if (!gone && e?.status !== 404 && e?.status !== 403) timer = window.setTimeout(ask, 60_000)
      })
    }
    setAnswer(null)
    ask()
    return () => { gone = true; window.clearTimeout(timer) }
  }, [http, module, channel])

  useEffect(() => {
    const box = stage.current
    if (!box || !answer) return
    let timer = 0
    let second = 0
    const clear = () => { drawn.current.forEach((d) => d.remove()); drawn.current.clear() }
    const step = () => {
      window.clearTimeout(timer)
      const t = Date.now() / 1000 + answer.off - behind()
      const up = hidden ? [] : upAt(answer.a.showings, t)
      const keep = new Set(up.map((s) => s.id))
      drawn.current.forEach((d, id) => { if (!keep.has(id)) { d.remove(); drawn.current.delete(id) } })
      for (const s of up) {
        if (drawn.current.has(s.id)) continue
        const reduced = window.matchMedia('(prefers-reduced-motion: reduce)').matches || document.documentElement.dataset.motion === 'reduced'
        const d = drawGraphic(box, s.graphic, { sec: s.sec, reduced, captions })
        // Joined part way through, its movement is part way too.
        if (!reduced) d.play(t - s.at)
        drawn.current.set(s.id, d)
        if (!said.current.has(s.id) && s.graphic.say) { said.current.add(s.id); announce(s.graphic.say) }
      }
      drawn.current.forEach((d) => d.tick(t))
      timer = window.setTimeout(step, nextChange(answer.a.showings, t, 30) * 1000)
    }
    step()
    second = window.setInterval(() => drawn.current.forEach((d) => d.tick(Date.now() / 1000 + answer.off - behind())), 1000)
    return () => { window.clearTimeout(timer); window.clearInterval(second); clear() }
  }, [answer, captions, hidden, behind])

  return <div className="ap-graphics"><div className="ap-graphics-stage" ref={stage} /></div>
}
