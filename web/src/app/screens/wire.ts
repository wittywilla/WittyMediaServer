// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The app's wire for server-driven pages (sdui/client.ts, Wire): /api/v2 through the app's own Http, so the sign-in
// cookie goes with every request. A page is renderScreen (POST /screens/{id}) and the menu renderMenu (POST /menu),
// each with what this window is (ScreenRequest); a page that hasn't changed answers 304 to its ETag. There is no diff
// route: a changed page comes again whole.

import type { Device } from '../../sdui/device'
import { SduiError } from '../../sdui/errors.ts'
import type { Answer, AskOptions, Wire } from '../../sdui/client'
import type { ScreenParams, ScreenRequest } from '../api/client.generated'
import { BASE, Failed, type Http } from '../api/http.ts'

// The words the contract has for what a page is about (ScreenParams). The rest of its address (a tab, an order, a filter,
// a time, what a module's page asks for) goes as `query`.
const PARAMS: (keyof ScreenParams)[] = ['item', 'show', 'library', 'collection', 'person', 'album', 'artist', 'name', 'q']

export type WindowSize = { width: number; height: number; scale: number }
const windowSize = (): WindowSize => ({ width: window.innerWidth, height: window.innerHeight, scale: window.devicePixelRatio || 1 })

export function screenRequest(device: Device, params: Record<string, string> = {}, size: WindowSize = windowSize()): ScreenRequest {
  const picked: ScreenParams = {}
  const query: Record<string, string> = {}
  for (const [k, v] of Object.entries(params)) {
    if (!v) continue
    if ((PARAMS as string[]).includes(k)) picked[k as 'item'] = v
    else query[k] = v
  }
  if (Object.keys(query).length) picked.query = query
  return {
    platform: device.platform,
    formFactor: device.formFactor,
    width: Math.round(size.width),
    height: Math.round(size.height),
    scalePercent: Math.round(size.scale * 100),
    locale: device.locale,
    capabilities: device.capabilities,
    nativeViews: device.views,
    ...(Object.keys(picked).length ? { params: picked } : {}),
  }
}

// An address the server wrote (a section's more items, a personal change) is a whole one; the Http adds the base.
const inApi = (path: string) => (path.startsWith(BASE + '/') ? path.slice(BASE.length) : path)

export function appWire(http: Http, who: () => string, size: () => WindowSize = windowSize): Wire {
  const ask = async <T,>(method: string, path: string, opts: AskOptions = {}): Promise<Answer<T>> => {
    let res: Response
    // A page's arrangement: the renderer asks by the address the page came with, which doesn't say whose, and reads an
    // answer of its own shape. It is this person's, and the server answers with the arrangement alone.
    const arrangement = /\/screens\/[^/?]+\/personal$/.test(path)
    try {
      res = await http.raw(method, inApi(path) + (arrangement ? '?for=me' : ''), opts.body, { signal: opts.signal, headers: opts.headers })
    } catch (e) {
      if (opts.signal?.aborted) throw e
      if (e instanceof Failed) throw new SduiError(e.status, e.message, e)
      throw e
    }
    const etag = res.headers.get('ETag') || ''
    if (res.status === 304) return { status: 304, etag, data: null }
    const text = await res.text()
    const data: unknown = text ? JSON.parse(text) : null
    return { status: res.status, etag, data: (arrangement && method === 'GET' ? { editable: true, personal: data ?? {} } : data) as T | null }
  }
  return {
    ask,
    who,
    page: (page, device, params) => ({ method: 'POST', path: `/screens/${encodeURIComponent(page)}`, body: screenRequest(device, params, size()) }),
    diff: null,
    // getSectionItems' own names: it refuses one it doesn't know.
    items: (device) => {
      const { platform, formFactor, width, height, scalePercent, locale } = screenRequest(device, {}, size())
      return Object.fromEntries(Object.entries({ platform, formFactor, width, height, scalePercent, locale }).filter(([, v]) => v !== undefined).map(([k, v]) => [k, String(v)]))
    },
    menu: (device) => ({ method: 'POST', path: '/menu', body: screenRequest(device, {}, size()) }),
    menuPersonal: `${BASE}/menu/personal?for=me`,
    personalBody: (p) => ({ personal: p }),
  }
}
