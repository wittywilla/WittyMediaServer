// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import type { MyStreaming, PlaybackDevice, PlaybackRequest, StreamingChoice } from '../api/client.generated'

// The picture size and data rate someone chose: for their account, at home and away from home, and for this device,
// which wins here. The server fits a stream to what the player asks for, so the choice goes along with each request to
// play: as the largest picture the device wants, and the most data. Plain rules and storage, so the tests run them.

export type Preset = { name: string; height: number; kbps: number }
export const PRESETS: Preset[] = [
  { name: '4K', height: 2160, kbps: 20000 }, { name: '1080p', height: 1080, kbps: 8000 }, { name: '720p', height: 720, kbps: 4000 },
  { name: '480p', height: 480, kbps: 1500 }, { name: '360p', height: 360, kbps: 800 },
]
export type Where = 'home' | 'away'

/** What a list of choices shows as chosen: auto, original, a preset's name, or custom for limits set in another way. */
export function entryOf(c: StreamingChoice | undefined): string {
  if (!c || c.mode === 'auto') return 'auto'
  if (c.mode !== 'limits') return 'original'
  const plain = !c.videoCodec && !c.audioKbps && !c.audioChannels
  return (plain && PRESETS.find((p) => p.height === c.maxHeight && p.kbps === c.maxKbps)?.name) || 'custom'
}

// A step of a title's own ladder, named as a request to play names it: h720-b4000.
const RUNG = /^h(\d+)-b(\d+)$/
export const rungId = (r: { height: number; bitrateKbps: number }) => `h${r.height}-b${r.bitrateKbps}`

export function choiceOf(entry: string): StreamingChoice {
  const r = RUNG.exec(entry)
  if (r) return { mode: 'limits', maxHeight: Number(r[1]), maxKbps: Number(r[2]) }
  const p = PRESETS.find((x) => x.name === entry)
  if (p) return { mode: 'limits', maxHeight: p.height, maxKbps: p.kbps }
  return { mode: entry === 'original' ? 'original' : 'auto' }
}

const least = (a?: number, b?: number) => (a && b ? Math.min(a, b) : a || b || undefined)

/** What holds here now: this device's own choice, else the account's; away from home never above the owner's limits. */
export function holds(mine: MyStreaming, device: string): StreamingChoice {
  if (device === 'auto') return mine.choice
  const c = choiceOf(device)
  if (!mine.away) return c
  const maxHeight = least(c.maxHeight, mine.awayLimits.maxHeight), maxKbps = least(c.maxKbps, mine.awayLimits.maxKbps)
  return maxHeight || maxKbps ? { mode: 'limits', maxHeight, maxKbps } : c
}

/** This device's own choice as the request says it, so it wins over the account's saved one. Nothing while it follows. */
export function qualityAsked(entry: string): Pick<PlaybackRequest, 'quality'> {
  if (entry === 'auto') return {}
  const c = choiceOf(entry)
  return { quality: c.mode === 'limits' ? rungId({ height: c.maxHeight!, bitrateKbps: c.maxKbps! }) : 'original' }
}

/** The device and the limit to ask with. The device's own abilities are never made larger. */
export function asked(device: PlaybackDevice, c: StreamingChoice | undefined): Pick<PlaybackRequest, 'device' | 'maxBitrateKbps'> {
  if (c?.mode !== 'limits') return { device }
  const d = { ...device }
  if (c.maxHeight) {
    // A screen that is said but not to show HDR shows none, so what the device takes is said with it.
    const hdr = [...new Set(device.video.flatMap((v) => v.hdr ?? []))]
    d.display = { ...(hdr.length ? { hdr } : {}), ...device.display, height: least(c.maxHeight, device.display?.height) }
  }
  if (c.videoCodec && device.video.some((v) => v.codec === c.videoCodec)) d.video = device.video.filter((v) => v.codec === c.videoCodec)
  if (c.audioChannels) d.audio = device.audio.map((a) => ({ ...a, maxChannels: least(c.audioChannels, a.maxChannels) }))
  return { device: d, ...(c.maxKbps ? { maxBitrateKbps: c.maxKbps } : {}) }
}

/** A data rate in words: 800 kbps, 4 Mbps, 1.5 Mbps. */
export const rate = (kbps: number, num: (n: number) => string = String) => (kbps < 1000 ? `${num(kbps)} kbps` : `${num(Math.round(kbps / 100) / 10)} Mbps`)

// ---------------------------------------------------------------- this device's own

const key = (where: Where) => 'wms.quality.' + where
export function deviceChoice(where: Where): string {
  try { const v = localStorage.getItem(key(where)); return v && (v === 'original' || RUNG.test(v) || PRESETS.some((p) => p.name === v)) ? v : 'auto' } catch { return 'auto' }
}
export function setDeviceChoice(where: Where, entry: string) {
  try { if (entry === 'auto') localStorage.removeItem(key(where)); else localStorage.setItem(key(where), entry) } catch { /* no storage: it lasts as long as nothing */ }
}

export type DeviceStreaming = 'auto' | 'standard' | 'robust'
// This browser's own choice of how videos travel to it, which wins over the server's. Kept under the name 0.9 used.
const STREAMING = 'wms.streaming'
export function deviceStreaming(): DeviceStreaming {
  try { const v = localStorage.getItem(STREAMING); return v === 'standard' || v === 'robust' ? v : 'auto' } catch { return 'auto' }
}
export function setDeviceStreaming(v: DeviceStreaming) {
  try { if (v === 'auto') localStorage.removeItem(STREAMING); else localStorage.setItem(STREAMING, v) } catch { /* for this visit only */ }
}
/** What a request to play says of it: nothing while this device follows the server. */
export const streamingAsked = (v: DeviceStreaming = deviceStreaming()): Pick<PlaybackRequest, 'streaming'> => (v === 'auto' ? {} : { streaming: v })

// Two more of this device's own, both on unless turned off: whether a video goes on while its tab or app is out of
// sight, and whether a stream that comes in several qualities follows the connection (off: the best one is held).
export type DeviceSwitch = 'backgroundPlay' | 'autoQuality'
export function deviceSwitch(name: DeviceSwitch): boolean {
  try { return localStorage.getItem('wms.' + name) !== 'off' } catch { return true }
}
export function setDeviceSwitch(name: DeviceSwitch, on: boolean) {
  try { if (on) localStorage.removeItem('wms.' + name); else localStorage.setItem('wms.' + name, 'off') } catch { /* no storage: it stays on */ }
}
