// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the network pages decide: who a choice lets in, what has to be asked first, and when a password is taken.
// Only words and numbers, so node --test can load this file.

import type { RemoteChange, RemoteSettings } from '../../api/client.generated'

/** Who a remote access choice lets in. */
export type Who = 'home' | 'private' | 'internet'

const PRIVATE = ['tailscale', 'netbird']
const INTERNET = ['router', 'proxy', 'vps']

export function whoCan(s: RemoteSettings, forced: boolean): Who {
  if (!s.enabled && !forced) return 'home'
  if (PRIVATE.includes(s.method)) return 'private'
  if (INTERNET.includes(s.method)) return 'internet'
  // No way chosen: anything that points at the internet counts as the internet, the more careful reading.
  return s.httpsMode !== 'off' || s.publicUrl || s.trustedProxies || s.portMapping ? 'internet' : 'private'
}

/** What must be asked before a change is sent. */
export type Ask = 'cutsYou' | 'closesHttps' | 'opensInternet'

export type Plan = { change: RemoteChange; asks: Ask[] }

/** `away` is whether the person choosing is connected from outside their home. Null when there is nothing to change. */
export function planFor(next: Who, s: RemoteSettings, forced: boolean, away: boolean): Plan | null {
  const now = whoCan(s, forced)
  if (next === now) return null
  if (next === 'home') return forced ? null : { change: { enabled: false }, asks: away ? ['cutsYou'] : [] }
  if (next === 'private') {
    const closes = s.httpsMode !== 'off' || s.portMapping
    return {
      change: { enabled: true, method: s.method === 'netbird' ? 'netbird' : 'tailscale', ...(closes ? { httpsMode: 'off', portMapping: false } : {}) },
      // From home only, a proxy, an outside address or the unencrypted door left from before lets the internet in again.
      asks: [...(closes ? ['closesHttps' as const] : []), ...(now === 'home' && (s.trustedProxies || s.publicUrl || s.allowPlainAway) ? ['opensInternet' as const] : [])],
    }
  }
  return { change: { enabled: true, method: INTERNET.includes(s.method) ? s.method : 'router' }, asks: ['opensInternet'] }
}

/** Letting the internet in without encryption takes the warning accepted; anything else than a tick refuses it. */
export const plainAwayChange = (on: boolean, accepted: boolean): RemoteChange | null =>
  !on ? { allowPlainAway: false } : accepted ? { allowPlainAway: true, acceptPlainAway: true } : null

/** A port as typed: empty or 0 is the usual one. Undefined when it isn't a port. */
export function portOf(text: string): number | undefined {
  const s = text.trim()
  if (!s) return 0
  return /^[0-9]{1,5}$/.test(s) && Number(s) <= 65535 ? Number(s) : undefined
}

/** The outside address is https or nothing. */
export const goodPublicUrl = (url: string) => !url.trim() || /^https:\/\/[^\s/?#]+/i.test(url.trim())

/** A test proves the way in only when it really came from outside. */
export const proves = (hit: { proof: boolean } | undefined) => hit?.proof === true

/** Signing-in settings that let more people, or with less proof, get at the sign-in page. They are asked about first. */
export function loosens(name: 'profilesAway' | 'pairingPin' | 'signInScreen', next: boolean | string): boolean {
  if (name === 'profilesAway') return next === true
  if (name === 'pairingPin') return next === false
  return next === 'profiles'
}

/**
 * A device that will sign in as an administrator takes that administrator's password again. The only administrator a
 * device can be connected as is the person asking, so: themselves, and they are one.
 */
export const needsPassword = (myRole: string, userId: string) => myRole === 'admin' && !userId

/** A whole number within bounds, or undefined. */
export function countIn(text: string, min: number, max: number): number | undefined {
  const s = text.trim()
  if (!/^[0-9]{1,7}$/.test(s)) return undefined
  const n = Number(s)
  return n >= min && n <= max ? n : undefined
}

/** Which one to let try again: its name, else its address; nothing for one with neither, which can't be let go alone. */
export const lockoutChoice = (l: { name?: string; address?: string }): { name: string } | { address: string } | null =>
  l.name ? { name: l.name } : l.address ? { address: l.address } : null

/** Whether a file has to be locked with words the server makes: whoever has it can guess at its password unseen. The
 * server decides the same. */
export const fileNeedsWords = (f: { administrator: boolean; hours: number; uses: number; asks: boolean }) =>
  f.administrator || f.hours > 24 || f.uses > 1 || !f.asks

/** What is plainly wrong with a person's own password for a file; the server judges how easy it is to guess. */
export function ownPasswordProblem(password: string, names: string[]): '' | 'short' | 'name' {
  if ([...password].length < 12) return 'short'
  const low = password.trim().toLowerCase()
  return names.some((n) => n.trim() && low === n.trim().toLowerCase()) ? 'name' : ''
}
