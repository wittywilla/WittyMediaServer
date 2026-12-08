// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// React as the app uses it, drawn once to a string: the app's stores (useSyncExternalStore) give no
// separate server snapshot, since the app is never drawn on a server; here their own snapshot is it.
import * as React from 'react-real'

export * from 'react-real'
export default React
export function useSyncExternalStore<T>(subscribe: (f: () => void) => () => void, get: () => T, server?: () => T): T {
  return React.useSyncExternalStore(subscribe, get, server ?? get)
}
