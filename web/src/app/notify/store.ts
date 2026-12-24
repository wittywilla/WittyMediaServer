// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the server last said about this profile's notifications (GET /me/notifications/changes): the number for the
// bell, and those that are on the screen as cards. Notices.tsx fills it; anything may read it.
import { useSyncExternalStore } from 'react'
import type { Notification, NotificationChanges } from '../api/client.generated'

let unread = 0
let cards: Notification[] = []
const listeners = new Set<() => void>()
const said = () => listeners.forEach((l) => l())
const subscribe = (l: () => void) => { listeners.add(l); return () => { listeners.delete(l) } }

/** The number for the bell: how many this profile hasn't read, on all its devices. */
export const useUnread = () => useSyncExternalStore(subscribe, () => unread)
export const useCards = () => useSyncExternalStore(subscribe, () => cards)

/** The watch party a link invites to (/party?room=<id>), or ''. */
export function partyRoom(link: string | undefined): string {
  const m = /^\/party\?(.*)$/.exec(link ?? '')
  return m ? new URLSearchParams(m[1]).get('room') ?? '' : ''
}

export const expired = (n: Notification) => !!n.expiresAt && Date.parse(n.expiresAt) <= Date.now()

// Something from before the page was opened is the bell's to say: a card is for what happens now. One that waits for an
// answer comes however old it is.
const FRESH_MS = 10 * 60_000
const fresh = (n: Notification) => n.urgent || Date.now() - Date.parse(n.createdAt) < FRESH_MS

/** Takes in what changed. Returns the ones that are to be announced as new. */
export function apply(changes: NotificationChanges): Notification[] {
  const gone = new Set(changes.gone)
  const still = new Set(changes.notifications.map((n) => n.id))
  let next = cards.filter((c) => !gone.has(c.id) && !expired(c) && (!changes.whole || still.has(c.id)))
  const news: Notification[] = []
  for (const n of changes.notifications) {
    const at = next.findIndex((c) => c.id === n.id)
    // Muted, turned down or over: not on the screen any more.
    if (n.read || n.show === 'list' || expired(n)) { if (at >= 0) next.splice(at, 1); continue }
    // Only alert makes a card. One that is on the screen is replaced whatever it says now.
    if (at >= 0) next = next.map((c, i) => (i === at ? n : c))
    else if (n.show === 'alert' && fresh(n)) next.push(n)
    if (n.show === 'alert' && fresh(n)) news.push(n)
  }
  unread = changes.unread
  cards = next
  said()
  return news
}

/** Takes one card off the screen here; it stays as unread as it was. */
export function hide(id: string) {
  if (!cards.some((c) => c.id === id)) return
  cards = cards.filter((c) => c.id !== id)
  said()
}

export function dropExpired() {
  if (!cards.some(expired)) return
  cards = cards.filter((c) => !expired(c))
  said()
}

/** Signed out, or another profile: nothing of the one before stays. */
export function reset() {
  unread = 0
  cards = []
  said()
}
