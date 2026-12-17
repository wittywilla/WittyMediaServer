// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Loads the frame's code once (its WebAssembly and the letters it measures with), and says when that failed, so the
// app can show it and try again rather than draw a page with no menu.

export type Loader<P> = { load: () => Promise<P>; failed: () => unknown; again: () => Promise<P> }

export function makeLoader<P>(fetch: () => Promise<P>): Loader<P> {
  let loading: Promise<P> | null = null
  let error: unknown = null
  const load = () => (loading ||= fetch().then(
    (p) => { error = null; return p },
    (e) => { error = e || new Error('the frame did not load'); loading = null; throw error },
  ))
  return { load, failed: () => error, again: () => { loading = null; return load() } }
}
