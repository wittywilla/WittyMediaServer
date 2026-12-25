// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A half-done edit kept on this device, so Back, a closed page or a lost connection loses nothing. Pure.

export type Draft<T> = { at: number; value: T }
export type Store = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>

const OLD_MS = 30 * 86_400_000

export const draftKey = (account: string, what: string) => `wms.draft.${account}.${what}`

/** The draft kept under a key; null when there is none, it is over 30 days old or it can't be read. */
export function readDraft<T>(store: Store, key: string, now: number): Draft<T> | null {
  try {
    const d = JSON.parse(store.getItem(key) ?? 'null') as Draft<T> | null
    if (d && typeof d.at === 'number' && now - d.at < OLD_MS && d.value !== undefined) return d
    if (d) store.removeItem(key)
  } catch { /* none, then */ }
  return null
}

/** False when the device won't keep it (full, or storage turned off). */
export function writeDraft<T>(store: Store, key: string, value: T, now: number): boolean {
  try { store.setItem(key, JSON.stringify({ at: now, value })); return true } catch { return false }
}

export function dropDraft(store: Store, key: string) {
  try { store.removeItem(key) } catch { /* nothing kept */ }
}
