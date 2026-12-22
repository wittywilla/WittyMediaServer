// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// This window's place in a party: its name for the server, and the room to come back to. And why a party said no.
import { t } from '../../i18n'
import { Failed } from '../api/http'
import { why } from '../words'
import type { SyncRoom } from '../api/client.generated'

const TAB = 'wms.party.tab', ROOM = 'wms.party.room', CODE = 'wms.party.code'
const read = (key: string) => { try { return sessionStorage.getItem(key) ?? '' } catch { return '' } }
const write = (key: string, value: string) => { try { if (value) sessionStorage.setItem(key, value); else sessionStorage.removeItem(key) } catch { /* for this visit only */ } }

export function windowName(): string {
  let id = read(TAB)
  if (!id) { id = Math.random().toString(36).slice(2) + Date.now().toString(36); write(TAB, id) }
  return id
}
export const keptRoom = () => read(ROOM)
export const keptCode = () => read(CODE)
export const keepRoom = (id: string, code = '') => { write(ROOM, id); write(CODE, code) }

// A room just joined, on its way to the page at its own address. `held`: it was joined by itself (a reload), so it waits
// for a press before it sounds.
// Only for a moment: coming back to the address later takes a press again, so nothing sounds by itself.
let handed: { room: SyncRoom; held: boolean; at: number } | null = null
export const handOn = (room: SyncRoom, held = false) => { handed = { room, held, at: Date.now() } }
export const taken = (code: string): { room: SyncRoom; held: boolean } | null => (handed && handed.room.code === code && Date.now() - handed.at < 2_000 ? handed : null)

/** Asks the app-wide invitations to look again now, after something here changed them. */
export const PARTY_CHANGED = 'wms-party-changed'
export const partyChanged = () => { window.dispatchEvent(new Event(PARTY_CHANGED)) }

export function partyWhy(e: unknown): string {
  if (e instanceof Failed) {
    if (e.code === 'no_room') return t('There is no watch party like that, or it has ended.')
    if (e.code === 'cant_watch') return t('This profile may not watch what is playing there.')
    if (e.code === 'full') return t('That watch party is full.')
    if (e.code === 'disabled') return t('Watch parties are turned off on this server.')
  }
  return why(e)
}

/** What is said when the server ends this member's part. */
export function closedWhy(reason: string): string {
  switch (reason) {
    case 'removed': return t('You were taken out of this watch party.')
    case 'replaced': return t('This watch party is now open in another window.')
    case 'signed-out': return t('You’ve been signed out. Sign in again.')
    case 'not-allowed': return t('This profile may no longer join watch parties.')
    case 'disabled': return t('Watch parties are turned off on this server.')
    default: return t('This watch party has ended.')
  }
}
