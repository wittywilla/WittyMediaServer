// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Quiet hours in the browser: what is kept on this device, and a Web Audio compressor between the video and the
// speakers while the hours run. The sums are player/quietHours.ts. Where it can't be done (no Web Audio, or an Apple
// browser, whose own HLS and AirPlay go silent once the sound is taken) nothing is touched and nothing is said.

import { useCallback, useEffect, useState, type RefObject } from 'react'
import { compressorFor, hoursEnd, quietFrom, quietNow, RATIO, type QuietHours } from '../../player/quietHours.ts'
import { isAppleMobile } from '../music/sound'
import { ownHlsWhole } from './media'

const KEY = 'wms.quietHours'
const SKIP = 'wms.quietHours.skip'
const CHANGED = 'wms-quiet-hours'
/** How long the player keeps saying it is on, though its controls are away. */
const SAY_MS = 6000

export const canQuiet = () => typeof AudioContext !== 'undefined' && !isAppleMobile() && !ownHlsWhole()

// What storage that can't be written would have kept, for as long as the page is open.
const memory = new Map<string, string>()
const read = (key: string): string | null => { try { return localStorage.getItem(key) ?? memory.get(key) ?? null } catch { return memory.get(key) ?? null } }
const write = (key: string, v: string) => { memory.set(key, v); try { localStorage.setItem(key, v) } catch { /* kept in memory */ } }

const kept = (): QuietHours => { try { return quietFrom(JSON.parse(read(KEY) ?? 'null')) } catch { return quietFrom(null) } }
const skipped = () => Number(read(SKIP)) || 0

/** The hours kept on this device, and a way to change them. A change starts afresh: "off for now" is forgotten. */
export function useQuietHours(): [QuietHours, (patch: Partial<QuietHours>) => void] {
  const [hours, setHours] = useState(kept)
  useEffect(() => {
    const again = () => setHours(kept())
    window.addEventListener(CHANGED, again)
    window.addEventListener('storage', again)
    return () => { window.removeEventListener(CHANGED, again); window.removeEventListener('storage', again) }
  }, [])
  const change = useCallback((patch: Partial<QuietHours>) => {
    write(KEY, JSON.stringify(quietFrom({ ...kept(), ...patch })))
    write(SKIP, '0')
    window.dispatchEvent(new Event(CHANGED))
  }, [])
  return [hours, change]
}

type Chain = { ctx: AudioContext; set: (on: boolean, volume: number) => void }
// An element whose sound is taken keeps that for good, so there is one chain for each.
const chains = new WeakMap<HTMLMediaElement, Chain>()

function take(el: HTMLMediaElement, ctx: AudioContext): Chain | null {
  let source: MediaElementAudioSourceNode
  try { source = ctx.createMediaElementSource(el) } catch { return null }
  // Surround stays surround while nothing is being quieted.
  try { ctx.destination.channelCount = ctx.destination.maxChannelCount } catch { /* the browser's own count */ }
  const comp = ctx.createDynamicsCompressor(), trim = ctx.createGain()
  comp.knee.value = 0; comp.ratio.value = RATIO; comp.attack.value = 0.005; comp.release.value = 0.25
  comp.connect(trim).connect(ctx.destination)
  source.connect(ctx.destination)
  let through = false
  const chain: Chain = {
    ctx,
    set: (on, volume) => {
      const c = compressorFor(volume)
      comp.threshold.value = c.threshold
      trim.gain.value = c.trim
      if (on === through) return
      through = on
      source.disconnect()
      source.connect(on ? comp : ctx.destination)
    },
  }
  chains.set(el, chain)
  return chain
}

/**
 * Quiet hours over a video element. `on`: the sound is being quieted now. `fresh`: it only just began, so say so even
 * with the controls away. `skip`: off until these hours end.
 */
export function useQuietSound(video: RefObject<HTMLVideoElement | null>): { on: boolean; fresh: boolean; skip: () => void } {
  const [hours] = useQuietHours()
  const [now, setNow] = useState(() => new Date())
  const [skipUntil, setSkipUntil] = useState(skipped)
  const due = canQuiet() && quietNow(now, hours, skipUntil)
  const [on, setOn] = useState(false)
  const [fresh, setFresh] = useState(false)

  // The clock is looked at only while hours are set.
  useEffect(() => {
    setNow(new Date()); setSkipUntil(skipped())
    if (!hours.on) return
    const look = () => { setNow(new Date()); setSkipUntil(skipped()) }
    const timer = window.setInterval(look, 15000)
    document.addEventListener('visibilitychange', look)
    return () => { window.clearInterval(timer); document.removeEventListener('visibilitychange', look) }
  }, [hours])

  useEffect(() => {
    const el = video.current
    if (!el) return
    const apply = () => chains.get(el)?.set(due, el.volume)
    let chain = chains.get(el)
    if (!chain && !due) { setOn(false); return }
    // The sound is taken only once the browser lets the context run (after a press): until then it plays as it was.
    let opening: AudioContext | null = chain ? null : new AudioContext()
    const ctx = chain?.ctx ?? opening!
    const wake = () => {
      if (ctx.state === 'closed') return
      if (ctx.state !== 'running') { void ctx.resume().catch(() => {}); return }
      if (!chain) { chain = take(el, ctx) ?? undefined; if (!chain) return; opening = null }
      apply()
      setOn(due)
    }
    wake()
    ctx.addEventListener('statechange', wake)
    el.addEventListener('volumechange', apply)
    el.addEventListener('play', wake)
    window.addEventListener('pointerdown', wake, true)
    window.addEventListener('keydown', wake, true)
    return () => {
      ctx.removeEventListener('statechange', wake)
      el.removeEventListener('volumechange', apply)
      el.removeEventListener('play', wake)
      window.removeEventListener('pointerdown', wake, true)
      window.removeEventListener('keydown', wake, true)
      if (opening) void opening.close().catch(() => {})
    }
  }, [due, video])

  // Closed with the element: after this turn, as React may run an effect twice on the same one.
  useEffect(() => {
    const el = video.current
    return () => { window.setTimeout(() => { if (el && !el.isConnected) void chains.get(el)?.ctx.close().catch(() => {}) }) }
  }, [video])

  useEffect(() => {
    setFresh(on)
    if (!on) return
    const timer = window.setTimeout(() => setFresh(false), SAY_MS)
    return () => window.clearTimeout(timer)
  }, [on])

  const skip = useCallback(() => {
    const until = hoursEnd(new Date(), hours.to)
    write(SKIP, String(until))
    setSkipUntil(until)
    setNow(new Date())
  }, [hours.to])

  return { on: on && due, fresh, skip }
}
