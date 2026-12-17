// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The app's frame from witty-screens' Frame (its WebAssembly build, scripts/frame-wasm.mjs): loaded after the page's
// first paint and kept, laid out again only when the menu, the window, the theme or the server's name changes, and
// painted for the state the frame is in (which entry is current, whether More, a group or a drawer is open, the clock).

import { useEffect, useMemo, useState, useSyncExternalStore } from 'react'
import { brandParts, DEFAULT_NAME } from '../../brandName'
import type { StyledPart } from '../../brandStyle'
import { brandMark, servedBrandParts, subscribeMark } from '../../theme'
import type { Document, Menu } from '../screens'
import { currentEntry, lettersReady, measure, themeJson, windowJson } from './inputs'
import type { Scene } from './scene'

type Pkg = typeof import('./pkg/witty_screens.js')
type Frame = InstanceType<Pkg['Frame']>

// What the frame shows now (FrameState): the app keeps it, and Frame.pick changes it.
export type FrameState = { current: string; route: string; open: boolean; drawer: number | null; more: boolean; group: string; clock: string; scrolled: boolean }

let loading: Promise<Pkg | null> | null = null
// The frame's code, once: after the page has painted, so the page never waits for it.
function load(): Promise<Pkg | null> {
  loading ||= Promise.all([import('./pkg/witty_screens.js'), lettersReady()])
    .then(async ([pkg]) => { await pkg.default(); return pkg })
    .catch((e) => { console.warn('The app\'s frame did not load:', e); return null })
  return loading
}

// Where the page sat last time, for this look and width: the first paint keeps the page there while the frame loads,
// so nothing jumps when it arrives.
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

const clockNow = () => new Date().toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' })

export function useFrame(menu: Menu | null, doc: Document | undefined, at: { pathname: string; search: string }, brand: { name: string; colouring: string }) {
  const [pkg, setPkg] = useState<Pkg | null>(null)
  useEffect(() => {
    let live = true
    const id = requestAnimationFrame(() => setTimeout(() => { void load().then((p) => { if (live) setPkg(p) }) }, 0))
    return () => { live = false; cancelAnimationFrame(id) }
  }, [])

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
  // The theme: read again when a theme's sheet arrives or the page's colours change (a module's tint, light or dark).
  const [theme, setTheme] = useState('')
  useEffect(() => {
    let t = 0
    const again = () => { clearTimeout(t); t = window.setTimeout(() => setTheme(themeJson()), 50) }
    again()
    const seen = new MutationObserver(again)
    seen.observe(document.head, { childList: true, subtree: true, attributes: true, attributeFilter: ['href', 'data-state'] })
    seen.observe(document.documentElement, { attributes: true, attributeFilter: ['style', 'class', 'data-theme', 'data-module'] })
    return () => { clearTimeout(t); seen.disconnect() }
  }, [])
  const served = useSyncExternalStore(subscribeMark, servedBrandParts)
  const mark = brandMark()
  const server = serverName(brand.name, brand.colouring, served, mark && mark.kind !== 'image' ? mark.text || mark.shown : '')

  const menuJson = useMemo(() => (menu?.shell ? JSON.stringify(menu) : ''), [menu])
  const frame: Frame | null = useMemo(() => {
    if (!pkg || !menuJson || !theme) return null
    try { return new pkg.Frame(menuJson, JSON.stringify(menu!.shell), size, theme, server, measure) } catch (e) { console.warn('The app\'s frame:', e); return null }
  }, [pkg, menuJson, size, theme, server]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => () => frame?.free(), [frame])

  // The state: the current entry follows the address; More, a group or a drawer opened by hand close when it changes.
  const [state, setState] = useState<FrameState>(() => ({ current: currentEntry(menu, at.pathname), route: at.pathname + at.search, open: false, drawer: null, more: false, group: '', clock: clockNow(), scrolled: false }))
  useEffect(() => { setState((s) => ({ ...s, current: currentEntry(menu, at.pathname), route: at.pathname + at.search, more: false, group: '' })) }, [menu, at.pathname, at.search])
  useEffect(() => { const t = setInterval(() => setState((s) => (s.clock === clockNow() ? s : { ...s, clock: clockNow() })), 15000); return () => clearInterval(t) }, [])

  const docJson = useMemo(() => (doc ? JSON.stringify(doc) : 'null'), [doc])
  const stateJson = JSON.stringify(state)
  const scene = useMemo<Scene | null>(() => { try { return frame ? JSON.parse(frame.scene(stateJson, docJson)) : null } catch (e) { console.warn('The app\'s frame:', e); return null } }, [frame, stateJson, docJson])
  const lookKey = (menu?.shell?.experience || '') + ' ' + (menu?.shell?.nav || '') + ' ' + innerWidth
  const insets = useMemo<number[]>(() => {
    if (!frame) return keptInsets(lookKey)
    try { const v = (JSON.parse(frame.page(docJson)).insets as number[]).map(Math.round); keepInsets(lookKey, v); return v } catch { return [0, 0, 0, 0] }
  }, [frame, docJson, lookKey])

  // Choosing a stop: what the frame says it does (an action for the app, or only a change of what is open).
  const pick = (stop: number): { type: string; to?: string; [k: string]: unknown } | null => {
    if (!frame) return null
    try {
      const r = JSON.parse(frame.pick(stateJson, docJson, stop)) as { state: FrameState; action?: { type: string; to?: string } | null }
      setState(r.state)
      return r.action || null
    } catch (e) { console.warn('The app\'s frame:', e); return null }
  }
  return { scene, insets, pick, rightToLeft: rtl, ready: !!scene }
}
