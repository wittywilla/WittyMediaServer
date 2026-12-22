// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Who may do what with accounts, apart from the pages (rules.test.mjs). The server decides; this only keeps the app from
// offering what it would refuse. A role or a field that isn't known gets the narrower answer.

import type { Role } from '../api/client.generated'

type Who = { id: string; role: Role }

export const isGrownUp = (role: Role) => role === 'admin' || role === 'adult'

/** Administrators look after everyone, adults only the kids' accounts. */
export const canManage = (me: Who, a: Who) => me.role === 'admin' || (me.role === 'adult' && a.role === 'kids')

/** Limits, screen time, what was watched and removal are for someone else's account that isn't an administrator's. */
export const canLimit = (me: Who, a: Who) => canManage(me, a) && a.id !== me.id && a.role !== 'admin'

/** The most an account may stream is the administrator's to set, for anyone else. */
export const canLimitStreaming = (me: Who, a: Who) => me.role === 'admin' && a.id !== me.id

/** The kinds of account this person may add. */
export const rolesToAdd = (role: Role): Role[] => (role === 'admin' ? ['kids', 'adult', 'guest', 'admin'] : role === 'adult' ? ['kids'] : [])

/** The shortest password: four for kids and guests, eight for everyone else. */
export const passwordMin = (role: Role) => (role === 'kids' || role === 'guest' ? 4 : 8)

/** Whether someone may change their own picture and name. Not known (not read yet, or failed) is no. */
export const mayEditSelf = (role: Role, features: { editProfile?: boolean } | undefined) => role === 'admin' || features?.editProfile === true

/** The name one signs in with is only for the grown up to change. */
export const mayEditNames = (role: Role, features: { editProfile?: boolean } | undefined) => isGrownUp(role) && mayEditSelf(role, features)

/** Megabits a second as typed, in kilobits for the server: 0 (or empty) is no limit, undefined isn't a number it takes. */
export function kbpsOf(text: string, max: number): number | undefined {
  const typed = text.trim().replace(',', '.')
  if (!typed) return 0
  if (!/^\d+(\.\d+)?$/.test(typed)) return undefined
  const kbps = Math.round(Number(typed) * 1000)
  return kbps <= max ? kbps : undefined
}

/** A pairing PIN as typed: the six digits the other device shows. Spaces are left out. */
export const pinOf = (typed: string): string | null => { const p = typed.replace(/\s/g, ''); return /^\d{6}$/.test(p) ? p : null }

/** How many tries at the PIN are left, where the server says (triesLeft); nothing where it doesn't. */
export function triesOf(request: object | null): number | undefined {
  const n = (request as { triesLeft?: unknown } | null)?.triesLeft
  return typeof n === 'number' && Number.isInteger(n) && n >= 0 ? n : undefined
}
