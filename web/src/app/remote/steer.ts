// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What a remote's commands do to a media element, and what one says of itself, as plain rules (steer.test.mjs) both
// players share. A command that isn't the element's own is left to the player: false.
import type { RemoteCommand, RemoteDeviceState } from '../api/client.generated'
import { seekTo } from './rules.ts'

type Media = Pick<HTMLMediaElement, 'currentTime' | 'duration' | 'paused' | 'volume' | 'muted' | 'playbackRate' | 'readyState'>

const between = (low: number, x: number, high: number) => Math.min(high, Math.max(low, x))

/** What every player says: how it is, its sound and its speed; and with a length, where it is. */
export function stateOf(m: Media | null, length: number, waiting: boolean): RemoteDeviceState {
  if (!m) return { status: 'buffering' }
  return {
    status: m.paused ? 'paused' : waiting ? 'buffering' : 'playing', volume: m.volume, muted: m.muted, rate: m.playbackRate || 1,
    ...(length > 0 ? { positionSec: m.currentTime, durationSec: length } : {}),
  }
}

export function steer(m: Media & { play: () => Promise<void>; pause: () => void }, command: RemoteCommand, length: number): boolean {
  switch (command.type) {
    case 'resume': void m.play().catch(() => { /* the browser wants a press here first: its play button is there */ }); return true
    case 'pause': m.pause(); return true
    case 'seek': m.currentTime = seekTo(command, m.currentTime, length); return true
    case 'volume': m.volume = between(0, command.level ?? m.volume, 1); if (m.volume > 0) m.muted = false; return true
    case 'mute': m.muted = command.muted ?? !m.muted; return true
    case 'rate': m.playbackRate = between(0.25, command.rate ?? 1, 4); return true
    default: return false
  }
}
