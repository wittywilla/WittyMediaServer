// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useCallback, useSyncExternalStore } from 'react'

// What a person has chosen for themselves. It's kept on the server, so it follows them from
// device to device, with a copy on this device so the first paint is already right. One choice
// is written at a time, so two devices changing different things both keep their change.

export type UI = Record<string, unknown>

// Where the choices are kept on the server: each app sets its own (setPrefStore), the new app over /me/preferences.
// Without one, they are kept on this device only.
export type PrefStore = { load: () => Promise<UI>; save: (key: string, value: unknown) => Promise<void> }
let store: PrefStore | null = null
export function setPrefStore(s: PrefStore) { store = s }

let ui: UI = {}
let owner: string | number = 0
let writes: Promise<unknown> = Promise.resolve()
let changes = 0
const listeners = new Set<() => void>()
const tell = () => listeners.forEach((l) => l())
const keep = () => { try { localStorage.setItem('wms.ui.' + owner, JSON.stringify(ui)) } catch { /* it's only a copy */ } }

// loadUserPrefs: when someone signs in, or the profile changes.
export function loadUserPrefs(userId: string | number) {
  if (userId === owner) return readUserPrefs()
  owner = userId
  try { ui = JSON.parse(localStorage.getItem('wms.ui.' + owner) || '{}') as UI } catch { ui = {} }
  tell()
  readUserPrefs()
}

// readUserPrefs: reads them again, after they changed somewhere else. What was just chosen here is written first.
export function readUserPrefs() {
  const whose = owner
  const at = changes
  writes.then(() => store?.load()).then((fresh) => {
    if (!fresh || owner !== whose || at !== changes) return
    ui = fresh
    keep()
    tell()
  }).catch(() => { /* this device's copy will do */ })
}


// setUserPref: null takes the choice away again.
export function setUserPref(key: string, value: unknown): Promise<void> {
  ui = { ...ui }
  if (value === null) delete ui[key]; else ui[key] = value
  changes++
  keep()
  tell()
  const done = writes.then(() => store?.save(key, value))
  writes = done.catch(() => { /* the next write starts clean */ })
  return done
}

export function getUserPref<T>(key: string, fallback: T): T {
  const v = ui[key]
  return v === undefined ? fallback : v as T
}

const subscribe = (l: () => void) => { listeners.add(l); return () => { listeners.delete(l) } }

export function useUserPref<T>(key: string, fallback: T): [T, (v: T | null) => Promise<void>] {
  const v = useSyncExternalStore(subscribe, () => ui[key])
  const set = useCallback((next: T | null) => setUserPref(key, next), [key])
  return [v === undefined ? fallback : v as T, set]
}
