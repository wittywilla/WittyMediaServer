// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The app's frame from witty-screens' Frame (its WebAssembly build, scripts/frame-wasm.mjs): loaded after the page's
// first paint and kept, laid out again only when the menu, the window, the theme or the server's name changes, and
// painted for the state the frame is in (which entry is current, whether More, a group or a drawer is open, the clock).

import { onRegion } from '../../i18n/formats.ts'
import { language } from '../../i18n'
import { useCallback, useEffect, useMemo, useState } from 'react'
import { brandParts, DEFAULT_NAME } from '../../brandName'
import type { StyledPart } from '../../brandStyle'
import type { Menu } from '../screens'
import { clockAt, followAddress, untilNextMinute, type FrameState } from './act'
import { frameCode, type Pkg } from './code'
import { currentEntry, measure, textScale, windowJson } from './inputs'
import { useThemeJson } from './useThemeJson'
import { cornerClosed, cornerKept, cornerState, currentCorner, moveCorner, setCornerMoving, setCornerPlace, useCorner, useCornerKept } from './corner'
import { isBackKey } from '../../ui/spatial'
import { usePageDock } from '../regions'
import { dockHasButtons } from './pageDocument'
import type { Scene } from './scene'

type Frame = InstanceType<Pkg['Frame']>

// Where the page sat last time, for this look and width. Frame::page answers it only once the frame's code is here,
// so until then the first paint keeps the page where it was, and nothing jumps when the frame arrives.
const INSETS = 'wms.frameInsets'
// The menu itself comes from the server, so before it is known the room is that of the last menu in this window (LAST).
const LAST = 'last '
// A window that is dragged larger passes many sizes: only the newest are kept.
const KEPT = 16
const keptInsets = (key: string, last: string): number[] => { try { const all = JSON.parse(localStorage.getItem(INSETS) || '{}'); return all[key] || all[LAST + last] || [0, 0, 0, 0] } catch { return [0, 0, 0, 0] } }
const keepInsets = (key: string, last: string, v: number[]) => { try { const all = JSON.parse(localStorage.getItem(INSETS) || '{}'); for (const k of [key, LAST + last]) { delete all[k]; all[k] = v } localStorage.setItem(INSETS, JSON.stringify(Object.fromEntries(Object.entries(all).slice(-KEPT)))) } catch { /* only for the next first paint */ } }

// The server's name as the frame draws it: the server's own colouring, part by part, so it survives every look.
function serverName(name: string, colouring: string, served: StyledPart[] | undefined, mark: string | undefined, picture: string | undefined): string {
  const shown = name || DEFAULT_NAME
  const parts: StyledPart[] = served?.length && served.map((p) => p.text).join('') === shown ? served : brandParts(shown, colouring)
  return JSON.stringify({
    name: shown,
    parts: parts.map((p) => ({ text: p.text, accent: !!p.accent, bold: !!p.bold, color: p.color ? { kind: p.color.kind, token: 'token' in p.color ? p.color.token : '', hex: 'hex' in p.color ? p.color.hex : '', stops: 'stops' in p.color ? p.color.stops : [] } : undefined })),
    mark: mark || '',
    picture: picture || '/icon.svg',
  })
}


// The server's name as this app has it: its parts in their colours, and its mark: the owner's letters or picture, or the logo
// (the old shell from its theme, the app from GET /server). A custom coloured name is drawn as sent.
export type Brand = { name: string; colouring: string; parts?: StyledPart[]; mark?: string; picture?: string }

// `doc`: the page's document as JSON, '' with no server-drawn page (pageDocument.ts).
export function useFrame(menu: Menu | null, doc: string, at: { pathname: string; search: string }, brand: Brand) {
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
  const [size, setSize] = useState(() => windowJson(rtl, textScale()))
  useEffect(() => {
    let t = 0
    const again = () => { clearTimeout(t); t = window.setTimeout(() => setSize(windowJson(document.documentElement.dir === 'rtl', textScale())), 120) }
    window.addEventListener('resize', again)
    const queries = ['(prefers-reduced-motion: reduce)', '(prefers-contrast: more)'].map((q) => matchMedia(q))
    queries.forEach((q) => q.addEventListener('change', again))
    const dir = new MutationObserver(again)
    dir.observe(document.documentElement, { attributes: true, attributeFilter: ['dir', 'class', 'style'] })
    // The browser says nothing when its text size changes, but a box measured in it changes size.
    const rule = document.createElement('div')
    rule.style.cssText = 'position:absolute;visibility:hidden;inline-size:1rem;block-size:0'
    document.body.append(rule)
    const text = new ResizeObserver(again)
    text.observe(rule)
    return () => { clearTimeout(t); text.disconnect(); rule.remove(); window.removeEventListener('resize', again); queries.forEach((q) => q.removeEventListener('change', again)); dir.disconnect() }
  }, [])
  const theme = useThemeJson()
  const server = serverName(brand.name, brand.colouring, brand.parts, brand.mark, brand.picture)

  // The frame's own words ("More", the key legend) are in the app's language, on every page.
  const menuJson = useMemo(() => (menu?.shell ? JSON.stringify({ ...menu, language: language() }) : ''), [menu])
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
    // And at once when how the time is written changes.
    const off = onRegion(tick)
    return () => { off(); clearTimeout(t); document.removeEventListener('visibilitychange', tick) }
  }, [])

  // Whether the page has scrolled under the bar, for a look whose bar lies over the page. Set only when it changes.
  useEffect(() => {
    const look = () => { const scrolled = window.scrollY > 8; setState((s) => (s.scrolled === scrolled ? s : { ...s, scrolled })) }
    look()
    window.addEventListener('scroll', look, { passive: true })
    return () => window.removeEventListener('scroll', look)
  }, [])

  // A module's view playing in the corner (corner.ts), and the page's dock it stands above.
  const corner = useCorner()
  const kept = useCornerKept()
  const dock = usePageDock()
  const full: FrameState = { ...state, corner: cornerState(corner, kept), dock }

  // The page's document, the same one for all the frame is asked. One it can't read is left out: a menu without the
  // page's extras, never no menu.
  const docJson = useMemo(() => {
    if (!frame || !doc) return ''
    try { frame.page(doc); return doc } catch (e) { console.warn('The app\'s frame:', e); return '' }
  }, [frame, doc])
  const stateJson = JSON.stringify(full)
  const scene = useMemo<Scene | null>(() => { try { return frame ? JSON.parse(frame.scene(stateJson, docJson)) : null } catch (e) { console.warn('The app\'s frame:', e); return null } }, [frame, stateJson, docJson])
  // Where the corner's view goes, drawn after the frame's scene (Frame::corner_at).
  useEffect(() => {
    if (!frame || !corner) { setCornerPlace(null); return }
    try {
      type At = { card: number[] | Rect; view: number[] | Rect } | null
      const ask = (json: string) => JSON.parse(frame.cornerAt(json, docJson)) as At
      const at = ask(stateJson)
      // Its room, from where the frame puts it at either end.
      const now = JSON.parse(stateJson) as FrameState
      const end = (share: number) => ask(JSON.stringify({ ...now, corner: { ...now.corner, place: [share, share] } }))
      const first = at && end(0), last = at && end(1)
      setCornerPlace(at && first && last && { card: rectOf(at.card), view: rectOf(at.view), free: { x: rectOf(last.card).x - rectOf(first.card).x, y: rectOf(last.card).y - rectOf(first.card).y } })
    } catch (e) { console.warn('The app\'s frame:', e); setCornerPlace(null) }
  }, [frame, corner, stateJson, docJson])
  useEffect(() => () => setCornerPlace(null), [])
  // While its Move button is on, the arrows of a keyboard or a remote move it, and Back or Escape ends the move. Bound
  // for as long as the frame is, so it comes before the app's other keys (tv/useTvKeys, tv.ts).
  useEffect(() => {
    const pressed = (e: KeyboardEvent) => {
      if (!cornerKept().moving || !currentCorner() || e.altKey || e.ctrlKey || e.metaKey) return
      const step = Math.max(16, window.innerWidth / 24)
      const by = e.key === 'ArrowLeft' ? [-step, 0] : e.key === 'ArrowRight' ? [step, 0] : e.key === 'ArrowUp' ? [0, -step] : e.key === 'ArrowDown' ? [0, step] : null
      if (by) moveCorner(by[0], by[1])
      else if (e.key === 'Escape' || isBackKey(e)) setCornerMoving(false)
      else return
      e.preventDefault()
      e.stopImmediatePropagation()
    }
    window.addEventListener('keydown', pressed, true)
    return () => { window.removeEventListener('keydown', pressed, true); setCornerMoving(false) }
  }, [])
  // Where the page sits: the frame's answer once its code is here; until then where it sat last time for this look and
  // window; and nowhere in from the edges when the frame failed to load, as there is no frame to leave room for.
  const lookKey = (menu?.shell?.experience || '') + ' ' + (menu?.shell?.nav || '') + ' ' + size
  const insets = useMemo<number[]>(() => {
    if (failed) return [0, 0, 0, 0]
    if (!frame) return keptInsets(lookKey, size)
    try { const v = (JSON.parse(frame.page(docJson)).insets as number[]).map(Math.round); keepInsets(lookKey, size, v); return v } catch { return [0, 0, 0, 0] }
  }, [frame, docJson, lookKey, size, failed])

  // Where the look, or the person, has the page's own dock: at the foot, under the bar at the top, a column at the end
  // edge (the page's room already leaves it out, `side` wide), or nowhere.
  const dockAt = useMemo<DockPlace>(() => {
    if (!frame) return { at: 'bottom', side: 0 }
    try {
      const r = JSON.parse(frame.dockAt(docJson, 1, 1)) as { x: number; y: number; w: number } | null
      if (!r) return { at: 'hidden', side: 0 }
      if (!dockHasButtons(docJson)) return { at: 'bottom', side: 0 }
      if (r.w <= 1) return { at: 'side', side: Math.round(frame.sideDockWidth(docJson)) }
      return { at: r.y < window.innerHeight / 2 ? 'top' : 'bottom', side: 0 }
    } catch { return { at: 'bottom', side: 0 } }
  }, [frame, docJson])

  // Choosing a stop: what the frame says it does (an action for the app, or only a change of what is open).
  const pick = (stop: number): { type: string; to?: string; [k: string]: unknown } | null => {
    if (!frame) return null
    try {
      const r = JSON.parse(frame.pick(stateJson, docJson, stop)) as { state: FrameState; action?: { type: string; to?: string } | null }
      // The corner is the view's to keep: Close stops it; Expand opens its page, which takes it back.
      if (cornerClosed(full, r.state, r.action)) currentCorner()?.stop()
      setCornerMoving(!!r.state.corner?.moving)
      setState({ ...r.state, corner: null, dock: 0 })
      return r.action || null
    } catch (e) { console.warn('The app\'s frame:', e); return null }
  }
  // A list the menu has open (More, a group, a library's drawer), for Back to close; and a television's side menu, which
  // is open while focus is in it.
  const listOpen = state.more || !!state.group || state.drawer !== null
  const shut = useCallback(() => setState((s) => ({ ...s, more: false, group: '', drawer: null })), [])
  const setOpen = useCallback((open: boolean) => setState((s) => (s.open === open ? s : { ...s, open })), [])
  return { scene, insets, dockAt, pick, listOpen, shut, setOpen, rightToLeft: rtl, ready: !!scene, failed, retry: () => setTries((n) => n + 1) }
}

export type DockPlace = { at: 'bottom' | 'top' | 'side' | 'hidden'; side: number }
type Rect = { x: number; y: number; w: number; h: number }
// A rectangle as Frame writes it: [x, y, w, h] or {x, y, w, h}.
const rectOf = (r: number[] | Rect): Rect => (Array.isArray(r) ? { x: r[0], y: r[1], w: r[2], h: r[3] } : r)
