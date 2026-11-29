// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Live TV's Auto quality: a channel at a rate the link carries. A live stream can't be made ahead and
// stored, so a stream faster than the link stalls every few seconds: a home server's upload, reached
// peer to peer from away, carries 5 to 20 Mbit/s, and a 1080p channel converted on a small machine came
// at 6 to 7. When the viewer hasn't chosen a quality, the channel starts on a step of LADDER (lower over
// peer to peer), and steps down when the stream needs more than the link gives, or keeps stalling; up
// again once the link has had plenty of room for a while.
//
// Every change of step is a new stream, which the viewer sees as a tune-in. So a change goes straight to
// the step that fits rather than one at a time, never to a step the server's own limit would make the
// same stream, and the step is kept on this device for each way it reaches the server (linkOf): a phone
// on the home network and the same phone away are two links, and each starts where it last settled.
//
// No imports, so it can be tested on its own.

export type Step = { height: number; kbps: number }
// 0 is no cap: the profile's own.
export const LADDER: Step[] = [{ height: 0, kbps: 0 }, { height: 1080, kbps: 6000 }, { height: 720, kbps: 3000 }, { height: 540, kbps: 1500 }, { height: 360, kbps: 800 }]
// Where a device reached peer to peer starts, before it has learned anything: 720p at 3 Mbit/s fits a
// 5 Mbit/s upload with room for its own spikes.
export const PEER_START = 2
// The stream may use this much of what the link gives; the rest is room for a burst and the network's own.
export const SHARE = 0.8
// Stalls in a window that mean the step is too high, whatever the arithmetic says.
export const STALLS = 2
// Up only with this much room for the step gone to (its cap times this), and never sooner than UP_AFTER_SEC.
export const UP_ROOM = 2.5
export const UP_AFTER_SEC = 90
// What a channel with no cap is taken to come at, for the room going up to it needs: a 1080p channel at
// the profile's own rate.
export const FULL_KBPS = 12000

export type Frag = { bytes: number; durationSec: number; loadMs: number }
export type Look = { frags: Frag[]; stalls: number; sinceChangeSec: number }
// The server's own limits for this viewer (the tune answer's quality.limits); 0 is none.
export type Limits = { maxHeight: number; maxKbps: number }
const NO_LIMITS: Limits = { maxHeight: 0, maxKbps: 0 }

const clampStep = (step: number) => Math.max(0, Math.min(LADDER.length - 1, Math.trunc(step) || 0))

// The choice string the server reads for a step (as player/quality.ts writes it): h<height>-b<kbps>.
export function stepChoice(step: number): string {
  const s = LADDER[clampStep(step)]
  return s.kbps ? `h${s.height}-b${s.kbps}` : ''
}

// The link a device is on, from what the tune answer says of it (quality.via, .away and .local):
//   home   on the home network, peer to peer or not
//   p2p    peer to peer from away, straight to the server
//   relay  peer to peer through a relay
//   away   away some other way (an address of the owner's, a reverse proxy)
export type Link = 'home' | 'p2p' | 'relay' | 'away'
export function linkOf(via: string, away: boolean, local: boolean): Link {
  if (local) return 'home'
  if (via === 'p2p-relay') return 'relay'
  if (via.startsWith('p2p')) return 'p2p'
  return away ? 'away' : 'home'
}

// The step a channel starts on: the one this device settled on over this link, or the link's own.
export function startStep(saved: number | null, link: string): number {
  if (saved != null && Number.isInteger(saved) && saved >= 0 && saved < LADDER.length) return saved
  return link === 'p2p' || link === 'relay' ? PEER_START : 0
}

// The rate a stream comes at, and what the link gave while loading it, in bits a second, from its last
// few fragments (sizes, their length in time, and how long each took to come).
export function rates(frags: Frag[]): { stream: number; link: number } {
  const bits = frags.reduce((n, f) => n + f.bytes * 8, 0)
  const sec = frags.reduce((n, f) => n + f.durationSec, 0)
  const load = frags.reduce((n, f) => n + f.loadMs, 0) / 1000
  return { stream: sec > 0 ? bits / sec : 0, link: load > 0 ? bits / load : 0 }
}

// What a step really gets from a server with limits: the smaller of the two, where 0 is "none".
const least = (a: number, b: number) => (a && b ? Math.min(a, b) : a || b)
const got = (step: number, lim: Limits): Step => ({ height: least(LADDER[step].height, lim.maxHeight), kbps: least(LADDER[step].kbps, lim.maxKbps) })
const more = (a: number, b: number) => (a || Infinity) > (b || Infinity)

// The step to be on now: the same one, a lower one (a higher number) or a higher one.
export function autoStep(step: number, look: Look, limits: Limits = NO_LIMITS): number {
  step = clampStep(step)
  if (look.frags.length < 3) return step
  const { stream, link } = rates(look.frags)
  const last = LADDER.length - 1
  if (step < last) {
    if (link > 0 && stream > SHARE * link) {
      // Straight to the first step the link carries.
      for (let s = step + 1; s < last; s++) if (LADDER[s].kbps * 1000 <= SHARE * link) return s
      return last
    }
    if (look.stalls >= STALLS) return step + 1
  }
  if (step > 0 && look.stalls === 0 && look.sinceChangeSec >= UP_AFTER_SEC) {
    const now = got(step, limits)
    // The best step there's room for, that the server would really send more for.
    for (let s = 0; s < step; s++) {
      const next = got(s, limits)
      if (!more(next.kbps, now.kbps) && !more(next.height, now.height)) continue
      if (link >= (next.kbps || FULL_KBPS) * 1000 * UP_ROOM) return s
    }
  }
  return step
}

// Why a change was made, for the playback report.
export function autoWhy(from: number, to: number, look: Look): string {
  if (to < from) return 'room'
  const { stream, link } = rates(look.frags)
  return link > 0 && stream > SHARE * link ? 'the link' : 'stalls'
}

// ------------------------------------------------------------------- this device's steps

const KEY = 'wms.tv.auto'
function load(): Record<string, unknown> {
  try {
    const v: unknown = JSON.parse(localStorage.getItem(KEY) || '{}')
    return v && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, unknown>) : {}
  } catch { return {} }
}
export function savedStep(link: string): number | null {
  const v = load()[link]
  return typeof v === 'number' && Number.isInteger(v) && v >= 0 && v < LADDER.length ? v : null
}
export function saveStep(link: string, step: number) {
  try { localStorage.setItem(KEY, JSON.stringify({ ...load(), [link]: clampStep(step) })) } catch { /* this visit only */ }
}
// The link this device was last on, so the next tune can ask for the right step before the server says.
const LINK = 'wms.tv.link'
const LINKS: string[] = ['home', 'p2p', 'relay', 'away']
export function lastLink(): Link {
  try { const v = localStorage.getItem(LINK) || ''; return (LINKS.includes(v) ? v : 'home') as Link } catch { return 'home' }
}
export function noteLink(link: Link) { try { localStorage.setItem(LINK, link) } catch { /* not kept */ } }

// The step this device is on over the link it was last on, and what live TV asks for with it when the
// viewer hasn't chosen a quality.
export const currentStep = () => startStep(savedStep(lastLink()), lastLink())
export const autoChoice = () => stepChoice(currentStep())
