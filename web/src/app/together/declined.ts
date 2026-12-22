// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The invitations this profile said no to, kept in this browser until their rooms are gone.
const key = (user: string) => 'wms.party.declined.' + user

export function declinedBy(user: string): string[] {
  try { const v = JSON.parse(localStorage.getItem(key(user)) ?? '[]'); return Array.isArray(v) ? v.filter((x) => typeof x === 'string') : [] } catch { return [] }
}
export function keepDeclined(user: string, ids: string[]) {
  try { if (ids.length) localStorage.setItem(key(user), JSON.stringify(ids)); else localStorage.removeItem(key(user)) } catch { /* for this visit only */ }
}
