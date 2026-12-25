// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What this app says about the device with every SDUI request (docs/SDUI.md, "What a
// client sends"), worked out from plain facts so it can be tested.

/** The locale pages are asked for in: the app's language, in the way this device writes it where they agree (English as
 * in en-GB, with its clock), so that a page's words and the app's own are in one language. */
export function localeFor(app: string, device: readonly string[]): string {
  if (!app) return device[0] || ''
  if (app.includes('-')) return app
  return device.find((l) => l.toLowerCase().split('-')[0] === app.toLowerCase()) || app
}

export type DeviceFacts = { width: number; height: number; tvMode: boolean; desktopShell: boolean; touch: boolean; pointer: boolean; reducedMotion: boolean; hdr: boolean; locale: string; uhd: boolean }

export type Device = { platform: string; formFactor: string; deviceClass?: string; viewport?: string; capabilities: string[]; locale: string; views: string[]
  // A stable name of this browser's own (device=), for the layout a profile chose here; never anything about the hardware.
  name?: string }

// The app's own views a NativeView can ask for. A module's web views are drawn as well (app/views/PlacedView.tsx), which
// the capability "moduleViews" says.
export const VIEWS = ['coverFlow']

export function breakpoint(width: number): string {
  return width < 600 ? 'compact' : width < 840 ? 'medium' : width < 1200 ? 'expanded' : 'large'
}

// TV mode is a television whatever the window; a narrow window is a phone and a touch
// screen of middling width a tablet, so each gets the sizes made for it; the rest is the
// web (or the desktop app around it).
export function describe(f: DeviceFacts, name = ''): Device {
  const platform = f.desktopShell ? 'desktop' : 'web'
  const capabilities = [f.touch && 'touch', f.pointer && 'pointer', 'keyboard', f.hdr && 'hdr', f.reducedMotion && 'reducedMotion', 'moduleViews'].filter(Boolean) as string[]
  const base = { platform, capabilities, locale: f.locale, views: VIEWS, ...(name ? { name } : {}) }
  if (f.tvMode) return { ...base, formFactor: 'tv', deviceClass: f.uhd ? '4k' : 'hd' }
  const viewport = `${Math.max(1, Math.round(f.width))}x${Math.max(1, Math.round(f.height))}`
  const formFactor = f.width < 600 ? 'phone' : f.touch && !f.pointer && f.width < 1200 ? 'tablet' : f.desktopShell ? 'desktop' : 'web'
  return { ...base, formFactor, viewport }
}

// Upright or ultrawide: the server draws the guide's preview and its hours for them.
function shape(viewport = ''): string {
  const [w, h] = viewport.split('x').map(Number)
  return !w || !h ? '' : h > w ? 'upright' : w > 2200 && w >= 2 * h ? 'ultrawide' : ''
}

// The part of the device a rendered page depends on: when it changes, ask again.
export const deviceKey = (d: Device, width: number) => [d.platform, d.formFactor, d.deviceClass || '', d.formFactor === 'tv' ? '' : breakpoint(width), shape(d.viewport), d.capabilities.includes('reducedMotion') ? 'rm' : '', d.views.join(','), d.locale].join('|')

export function query(d: Device, extra: Record<string, string | undefined> = {}): string {
  const q = new URLSearchParams()
  q.set('platform', d.platform)
  q.set('formFactor', d.formFactor)
  if (d.deviceClass) q.set('deviceClass', d.deviceClass)
  if (d.viewport) q.set('viewport', d.viewport)
  if (d.views.length) q.set('views', d.views.join(','))
  if (d.capabilities.length) q.set('capabilities', d.capabilities.join(','))
  if (d.locale) q.set('locale', d.locale)
  if (d.name) q.set('device', d.name)
  for (const [k, v] of Object.entries(extra)) if (v) q.set(k, v)
  return q.toString()
}

// deviceName: this browser's own name for the server's per-device choices (the layout), made
// once and kept: letters, digits and - only, and random, so it says nothing about the machine.
export function deviceName(desktop: boolean, store: Pick<Storage, 'getItem' | 'setItem'> | null, random: () => string): string {
  const KEY = 'wms.sdui.device'
  try {
    const had = store?.getItem(KEY) || ''
    if (/^[a-z0-9-]{4,64}$/.test(had)) return had
    const made = `${desktop ? 'desktop' : 'web'}-${random().replace(/[^a-z0-9]/g, '').slice(0, 16) || '0'}`
    store?.setItem(KEY, made)
    return made
  } catch { return '' }
}
