// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The old shell's side of the renderer (sdui/host.tsx, sdui/client.ts' Wire): the Go server's /api/v1/sdui, the
// shell's state and audio player. It goes with the old shell when web/src/app replaces it.

import { lazy, useMemo, type ReactNode } from 'react'
import { api, ApiError, getToken, mediaUrl, profileName, serverBase } from '../api'
import { useAudio } from '../audio/player'
import { useApp } from '../state'
import { setWire, type Answer, type AskOptions, type Wire } from '../sdui/client'
import { query } from '../sdui/device'
import { setAddresses, setSlots, SduiHostProvider, type SduiHost } from '../sdui/host'
import { setPrefStore, type UI } from '../ui/userPrefs'
import { PageHead } from '../pages/settings/ui'

async function askV1<T>(method: string, path: string, opts: AskOptions = {}): Promise<Answer<T>> {
  const headers: Record<string, string> = { ...(opts.headers || {}) }
  const tok = getToken()
  if (tok) headers.Authorization = 'Bearer ' + tok
  if (opts.body !== undefined) headers['Content-Type'] = 'application/json'
  let res: Response
  try {
    res = await fetch(serverBase() + path, { method, headers, body: opts.body === undefined ? undefined : JSON.stringify(opts.body), credentials: 'same-origin', signal: opts.signal })
  } catch (e) {
    if (opts.signal?.aborted) throw e
    throw new ApiError(0, "Can't reach your server. Check that WittyMediaServer is running and that this device can reach it.")
  }
  if (res.status === 304) return { status: 304, etag: res.headers.get('ETag') || '', data: null }
  const text = await res.text()
  let data: unknown = null
  try { data = text ? JSON.parse(text) : null } catch { data = { error: text } }
  if (!res.ok) throw new ApiError(res.status, (data as { error?: string } | null)?.error || res.statusText, data)
  return { status: res.status, etag: res.headers.get('ETag') || '', data: data as T }
}

export const SDUI_BASE = '/api/v1/sdui'

const v1: Wire = {
  ask: askV1,
  who: () => getToken() + ' ' + serverBase(),
  page: (page, device, params, preview) => ({ method: 'GET', path: `${SDUI_BASE}/pages/${encodeURIComponent(page)}?${query(device, { ...params, preview: preview || undefined })}` }),
  diff: (page, device, params, preview, since) => `${SDUI_BASE}/pages/${encodeURIComponent(page)}/diff?${query(device, { ...params, preview: preview || undefined })}&since=${encodeURIComponent(since)}`,
  menu: (device, preview) => ({ method: 'GET', path: `${SDUI_BASE}/navigation?${query(device, { preview: preview || undefined })}` }),
  menuPersonal: `${SDUI_BASE}/navigation/personal`,
  personalBody: (p) => p,
}

setWire(v1)
setAddresses({
  media: mediaUrl,
  poster: (itemId, width) => mediaUrl(`/api/items/${encodeURIComponent(itemId)}/poster?w=${width}`),
  origin: () => serverBase() || window.location.origin,
})

// A profile's own choices, kept with it on the Go server.
// Other parts of the old app write to /me/ui as well, so one choice is put into what is there now.
setPrefStore({
  load: () => api.get<UI>('/me/ui'),
  save: async (key, value) => {
    const next = { ...await api.get<UI>('/me/ui') }
    if (value === null) delete next[key]; else next[key] = value
    await api.put('/me/ui', next)
  },
})

// The shell's own parts of pages: its detail tools and rows, native views and title videos.
setSlots({
  detailExtras: lazy(() => import('../sdui/extras/DetailExtras')),
  nativeView: lazy(() => import('../sdui/render/NativeViewHost')),
  titleCanvas: lazy(() => import('../canvas/CanvasVideo').then((m) => ({ default: m.TitleCanvas }))),
  albumCanvas: lazy(() => import('../canvas/CanvasVideo').then((m) => ({ default: m.AlbumCanvas }))),
  pageHead: PageHead,
})

// SduiHostFromShell: what the renderer needs, from the shell's own state.
export function SduiHostFromShell({ children }: { children: ReactNode }) {
  const { user, libraries } = useApp()
  const { current, playing } = useAudio()
  const token = getToken()
  const host = useMemo<SduiHost>(() => ({
    user: user ? { id: String(user.id), name: profileName(user), admin: user.isAdmin } : null,
    libraries: libraries.map((l) => ({ id: String(l.id), name: l.name, type: l.type, console: l.console })),
    who: token + ' ' + serverBase(),
    audio: { current: current ? { id: current.id } : null, playing },
  }), [user, libraries, token, current, playing])
  return <SduiHostProvider value={host}>{children}</SduiHostProvider>
}
