// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The app's frame from witty-screens' Frame (its WebAssembly build, scripts/frame-wasm.mjs): loaded after the page's
// first paint and kept, laid out again only when the menu, the window, the theme or the server's name changes, and
// painted for the state the frame is in (which entry is current, whether More, a group or a drawer is open, the clock).

import { useEffect, useMemo, useState } from 'react'
import { brandParts, DEFAULT_NAME } from '../../brandName'
import type { StyledPart } from '../../brandStyle'
import type { Document, Menu } from '../screens'
import { clockAt, followAddress, untilNextMinute, type FrameState } from './act'
import { currentEntry, lettersReady, measure, themeJson, windowJson } from './inputs'
import { makeLoader } from './load'
import { cornerClosed, cornerState, currentCorner, setCornerPlace, useCorner } from './corner'
import { usePageDock } from '../regions'
import type { Scene } from './scene'

type Pkg = typeof import('./pkg/witty_screens.js')
type Frame = InstanceType<Pkg['Frame']>

// The frame's code, once: after the page has painted, so the page never waits for it.
const frameCode = makeLoader<Pkg>(() => Promise.all([import('./pkg/witty_screens.js'), lettersReady()]).then(async ([pkg]) => { await pkg.default(); return pkg }))

// Where the page sat last time, for this look and width. Frame::page answers it only once the frame's code is here,
// so until then the first paint keeps the page where it was, and nothing jumps when the frame arrives.
const INSETS = 'wms.frameInsets'
const keptInsets = (key: string): number[] => { try { return JSON.parse(localStorage.getItem(INSETS) || '{}')[key] || [0, 0, 0, 0] } catch { return [0, 0, 0, 0] } }
const keepInsets = (key: string, v: number[]) => { try { const all = JSON.parse(localStorage.getItem(INSETS) || '{}'); all[key] = v; localStorage.setItem(INSETS, JSON.stringify(all)) } catch { /* only for the next first paint */ } }

// The server's name as the frame draws it: the server's own colouring, part by part, so it survives every look.
function serverName(name: string, colouring: string, served: StyledPart[] | undefined, mark: string | undefined): string {
  const shown = name || DEFAULT_NAME
  const parts: StyledPart[] = served?.length && served.map((p) => p.text).join('') === shown ? served : brandParts(shown, colouring)
  return JSON.stringify({
    name: shown,
    parts: parts.map((p) => ({ text: p.text, accent: !!p.accent, bold: !!p.bold, color: p.color ? { kind: p.color.kind, token: 'token' in p.color ? p.color.token : '', hex: 'hex' in p.color ? p.color.hex : '', stops: 'stops' in p.color ? p.color.stops : [] } : undefined })),
    mark: mark || '',
  })
}


// The server's name as this app has it: its parts in their colours and the text of its mark, if the server sent them
// (the old shell from its theme, the app from GET /server). A custom coloured name is drawn as sent.
export type Brand = { name: string; colouring: string; parts?: StyledPart[]; mark?: string }

export function useFrame(menu: Menu | null, doc: Document | undefined, at: { pathname: string; search: string }, brand: Brand) {
  const [pkg, setPkg] = useState<Pkg | null>(null)
  const [failed, setFailed] = useState(false)
  const [tries, setTries] = useState(0)
  useEffect(() => {
    let live = true
    const got = (p: Pkg) => { if (live) { setPkg(p); setFailed(false) } }
    const lost = (e: unknown) => { console.error('The app\'s frame did not load:', e); if (live) setFailed(true) }
    const id = requestAnimationFrame(() => setTimeout(() => { (tries ? frameCode.again() : frameCode.load()).then(got, lost) }, 0))
    return () => { live = false; cancelAnimationFrame(id) }
  }, [tries])

  // What the frame is laid out for. The window and the person's settings are read again when they change.
  const rtl = typeof document !== 'undefined' && document.documentElement.dir === 'rtl'
  const [size, setSize] = useState(() => windowJson(rtl))
  useEffect(() => {
    let t = 0
    const again = () => { clearTimeout(t); t = window.setTimeout(() => setSize(windowJson(document.documentElement.dir === 'rtl')), 120) }
    window.addEventListener('resize', again)
    const queries = ['(prefers-reduced-motion: reduce)', '(prefers-contrast: more)'].map((q) => matchMedia(q))
    queries.forEach((q) => q.addEventListener('change', again))
    const dir = new MutationObserver(again)
    dir.observe(document.documentElement, { attributes: true, attributeFilter: ['dir'] })
    return () => { clearTimeout(t); window.removeEventListener('resize', again); queries.forEach((q) => q.removeEventListener('change', again)); dir.disconnect() }
  }, [])
  // The theme: read again only when it can have changed: a theme's sheet is added, removed or has loaded (theme.ts
  // applyTheme), the root's own colours or theme change (a custom theme, a module's tint), or light and dark swap.
  const [theme, setTheme] = useState('')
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
  const server = serverName(brand.name, brand.colouring, brand.parts, brand.mark || '')

  const menuJson = useMemo(() => (menu?.shell ? JSON.stringify(menu) : ''), [menu])
  const frame: Frame | null = useMemo(() => {
    if (!pkg || !menuJson || !theme) return null
    try { return new pkg.Frame(menuJson, JSON.stringify(menu!.shell), size, theme, server, measure) } catch (e) { console.warn('The app\'s frame:', e); return null }
  }, [pkg, menuJson, size, theme, server]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => () => frame?.free(), [frame])

  // The state: the current entry follows the address; More, a group or a drawer opened by hand close when it changes.
  const [state, setState] = useState<FrameState>(() => ({ current: currentEntry(menu, at.pathname), route: at.pathname + at.search, open: false, drawer: null, more: false, group: '', clock: clockAt(new Date()), scrolled: false, corner: null, dock: 0 }))
  useEffect(() => { setState((s) => followAddress(s, menu, at.pathname, at.search)) }, [menu, at.pathname, at.search])
  // The clock: changed at the start of each minute, and not at all while the window is hidden.
  useEffect(() => {
    let t = 0
    const tick = () => {
      clearTimeout(t)
      if (document.hidden) return
      const now = new Date()
      setState((s) => (s.clock === clockAt(now) ? s : { ...s, clock: clockAt(now) }))
      t = window.setTimeout(tick, untilNextMinute(now))
    }
    tick()
    document.addEventListener('visibilitychange', tick)
    return () => { clearTimeout(t); document.removeEventListener('visibilitychange', tick) }
  }, [])

  // A module's view playing in the corner (corner.ts), and the page's dock it stands above.
  const corner = useCorner()
  const dock = usePageDock()
  const full: FrameState = { ...state, corner: cornerState(corner), dock }

  const docJson = useMemo(() => (doc ? JSON.stringify(doc) : 'null'), [doc])
  const stateJson = JSON.stringify(full)
  const scene = useMemo<Scene | null>(() => { try { return frame ? JSON.parse(frame.scene(stateJson, docJson)) : null } catch (e) { console.warn('The app\'s frame:', e); return null } }, [frame, stateJson, docJson])
  // Where the corner's view goes, drawn after the frame's scene (Frame::corner_at).
  useEffect(() => {
    if (!frame || !corner) { setCornerPlace(null); return }
    try {
      const at = JSON.parse(frame.cornerAt(stateJson, docJson)) as { card: number[] | Rect; view: number[] | Rect } | null
      setCornerPlace(at && { card: rectOf(at.card), view: rectOf(at.view) })
    } catch (e) { console.warn('The app\'s frame:', e); setCornerPlace(null) }
  }, [frame, corner, stateJson, docJson])
  useEffect(() => () => setCornerPlace(null), [])
  // Where the page sits: the frame's answer once its code is here; until then where it sat last time for this look and
  // window; and nowhere in from the edges when the frame failed to load, as there is no frame to leave room for.
  const lookKey = (menu?.shell?.experience || '') + ' ' + (menu?.shell?.nav || '') + ' ' + size
  const insets = useMemo<number[]>(() => {
    if (failed) return [0, 0, 0, 0]
    if (!frame) return keptInsets(lookKey)
    try { const v = (JSON.parse(frame.page(docJson)).insets as number[]).map(Math.round); keepInsets(lookKey, v); return v } catch { return [0, 0, 0, 0] }
  }, [frame, docJson, lookKey, failed])

  // Choosing a stop: what the frame says it does (an action for the app, or only a change of what is open).
  const pick = (stop: number): { type: string; to?: string; [k: string]: unknown } | null => {
    if (!frame) return null
    try {
      const r = JSON.parse(frame.pick(stateJson, docJson, stop)) as { state: FrameState; action?: { type: string; to?: string } | null }
      // The corner is the view's to keep: Close stops it; Expand opens its page, which takes it back.
      if (cornerClosed(full, r.state, r.action)) currentCorner()?.stop()
      setState({ ...r.state, corner: null, dock: 0 })
      return r.action || null
    } catch (e) { console.warn('The app\'s frame:', e); return null }
  }
  return { scene, insets, pick, rightToLeft: rtl, ready: !!scene, failed, retry: () => setTries((n) => n + 1) }
}

type Rect = { x: number; y: number; w: number; h: number }
// A rectangle as Frame writes it: [x, y, w, h] or {x, y, w, h}.
const rectOf = (r: number[] | Rect): Rect => (Array.isArray(r) ? { x: r[0], y: r[1], w: r[2], h: r[3] } : r)
