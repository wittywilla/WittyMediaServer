// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What TV mode changes on every page (tv-mode.css), fetched when it is first on. It goes where the app's own stylesheets
// end, before those of the parts fetched later, so the rules keep their order.
import href from './tv-mode.css?url'

const place = typeof document === 'undefined' ? null : document.head.appendChild(document.createComment('tv-mode'))
let loading: Promise<void> | null = null

export function loadTvStyles(): Promise<void> {
  return loading ??= new Promise<void>((resolve) => {
    const link = document.createElement('link')
    link.rel = 'stylesheet'
    link.href = href
    link.onload = () => resolve()
    // Without it the pages still work; it is asked for again next time.
    link.onerror = () => { link.remove(); loading = null; resolve() }
    document.head.insertBefore(link, place)
  })
}
