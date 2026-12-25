// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The little that the whole app has to know of what is kept on this device, without loading the rest: whether this
// browser can keep anything, whose copies may be shown while the server can't be reached, and whether there are any.
import { elsewhere } from '../../elsewhere'

/**
 * Whether this browser can keep a title and play it with no network. All of it needs a secure address (https, or this
 * computer itself): there is no service worker and no file storage without one. An app that reaches the server through
 * the Connect page has no service worker of its own.
 */
export const canKeep = (): boolean =>
  !elsewhere() && window.isSecureContext && 'serviceWorker' in navigator && 'caches' in window && 'indexedDB' in window
  && 'locks' in navigator && typeof navigator.storage?.getDirectory === 'function' && typeof navigator.storage.estimate === 'function'

const WHO = 'wms.kept'
type Who = { account: string; any: boolean }

/** Whose copies this device shows while the server can't say who is signed in: whoever was, last. */
export function keptFor(): Who | null {
  try { const v = JSON.parse(localStorage.getItem(WHO) ?? 'null') as Who | null; return v && typeof v.account === 'string' ? v : null } catch { return null }
}
export function setKeptFor(who: Who | null) {
  try { if (who) localStorage.setItem(WHO, JSON.stringify(who)); else localStorage.removeItem(WHO) } catch { /* storage off: nothing is kept there */ }
}
const EVER = 'wms.kept.ever'
/** Whether anything was ever kept here: without it nothing of all this is loaded. */
export const keptBefore = (): boolean => { try { return localStorage.getItem(EVER) === '1' } catch { return false } }
export const setKeptBefore = () => { try { localStorage.setItem(EVER, '1') } catch { /* storage off */ } }

/** Signed out: until the same person signs in again, nothing of theirs is shown here. */
export const forgetKeptFor = () => { setKeptFor(null); window.dispatchEvent(new Event(NOBODY)) }
export const NOBODY = 'wms-kept-nobody'
/** Whether there is something to show with no network. */
export const keptHere = (): boolean => canKeep() && keptFor()?.any === true
