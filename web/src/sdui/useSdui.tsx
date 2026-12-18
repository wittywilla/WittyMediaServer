// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { lazy, Suspense, useEffect, useState, type ReactNode } from 'react'
import { useLocation } from 'react-router-dom'
import { origin, useHost } from './host'
import { onPreview, prefetchPage, serverFeatures } from './client'
import { resolve } from './routes'
import { useDevice } from './useDevice'
import { ownLibraryTab } from './native'
import { t } from '../i18n'

const SduiPage = lazy(() => SduiPageCode())

// What the server could do the last time it was asked, kept on this device so the first
// page drawn is already the right kind.
const KEY = 'wms.features.'
function keptFeatures(): Set<string> | null {
  try { const v = localStorage.getItem(KEY + origin()); return v ? new Set(JSON.parse(v) as string[]) : null } catch { return null }
}

// useFeatures: the server's feature names; null until the first answer on this device.
export function useFeatures(): Set<string> | null {
  const { user, who } = useHost()
  const [f, setF] = useState<Set<string> | null>(keptFeatures)
  useEffect(() => {
    if (!user) return
    let live = true
    serverFeatures().then((got) => {
      if (!live) return
      if (got.size) { try { localStorage.setItem(KEY + origin(), JSON.stringify([...got])) } catch { /* only a copy */ } }
      setF((was) => (was && was.size === got.size && [...got].every((x) => was.has(x)) ? was : got))
    })
    return () => { live = false }
  }, [user?.id, who]) // eslint-disable-line react-hooks/exhaustive-deps
  return f
}

// usePreviewChanges: draw again when an administrator starts or stops looking at the draft.
export function usePreviewChanges() {
  const [, setN] = useState(0)
  useEffect(() => onPreview(() => setN((n) => n + 1)), [])
}

// SduiRoute: the page at this address. Server-driven where the address is one of the server's
// pages; otherwise the app's own (`fallback`).
let pageCode = false
const SduiPageCode = () => import('./SduiPage').then((m) => { pageCode = true; return m })

export function SduiRoute({ fallback, loading }: { fallback: ReactNode; loading?: ReactNode }) {
  const device = useDevice()
  const { libraries } = useHost()
  const loc = useLocation()
  usePreviewChanges()
  const at = resolve(loc.pathname, loc.search)
  if (!at || at.kind !== 'page' || !at.page) return <>{fallback}</>
  // A tab only the app's own page has (a music library's Songs, Playlists): that page.
  if (at.page === 'library' && ownLibraryTab(at.params, libraries)) return <>{fallback}</>
  if (!pageCode) prefetchPage(at.page, device, at.params)
  return <Suspense fallback={loading ?? <div className="loading-box" role="status" aria-label={t('Loading')}><div className="spinner" /></div>}><SduiPage page={at.page} params={at.params} fallback={fallback} /></Suspense>
}
