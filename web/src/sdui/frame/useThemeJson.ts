// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The theme in use, as witty-screens takes it (inputs.ts themeJson). Read again only when it can have changed: a theme's
// sheet is added, removed or has loaded (theme.ts applyTheme), the root's own colours or theme change (a custom theme, a
// module's tint), or light and dark swap.

import { useEffect, useState } from 'react'
import { themeJson } from './inputs'

/** now: read it for the first drawing too, for what is drawn in its colours from the start. Else it is empty until then. */
export function useThemeJson(now = false): string {
  const [theme, setTheme] = useState(() => (now ? themeJson() : ''))
  useEffect(() => {
    let t = 0
    const again = () => { clearTimeout(t); t = window.setTimeout(() => setTheme(themeJson()), 50) }
    again()
    const sheets = new MutationObserver(again)
    sheets.observe(document.head, { childList: true })
    const root = new MutationObserver(again)
    root.observe(document.documentElement, { attributes: true, attributeFilter: ['style', 'data-theme', 'data-module'] })
    const loaded = (e: Event) => { if ((e.target as Element | null)?.matches?.('link[data-wms-theme]')) again() }
    document.head.addEventListener('load', loaded, true)
    const dark = matchMedia('(prefers-color-scheme: dark)')
    dark.addEventListener('change', again)
    return () => { clearTimeout(t); sheets.disconnect(); root.disconnect(); document.head.removeEventListener('load', loaded, true); dark.removeEventListener('change', again) }
  }, [])
  return theme
}
