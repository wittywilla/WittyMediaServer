// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Where a floating panel over the player sits (the on-screen remote on a computer): dragged by its header, kept inside
// the player after drags and window changes, remembered on this device with how see-through it is. Arrow keys on the
// header move it too, so it needs no mouse. Pixels from the player's top-left corner; null is the default spot, at the
// bottom on the far side, above the bar.
import { useCallback, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent as ReactPointer } from 'react'

export type Place = { x: number | null; y: number | null; alpha: number }
export const ALPHAS = [0.92, 0.75, 0.55, 0.35]
const EDGE = 4, FAR = 18, ABOVE_BAR = 96, STEP = 16

export function readPlace(key: string): Place {
  try {
    const g = JSON.parse(localStorage.getItem(key) || '') as Partial<Place>
    return { x: typeof g.x === 'number' ? g.x : null, y: typeof g.y === 'number' ? g.y : null, alpha: ALPHAS.includes(g.alpha as number) ? g.alpha as number : ALPHAS[0] }
  } catch { return { x: null, y: null, alpha: ALPHAS[0] } }
}

/** A place kept inside a box of W by H, for a panel of w by h. In a right-to-left page the default spot is the other side. */
export function clampPlace(g: Place, box: { W: number; H: number; w: number; h: number }, rtl = false): Place {
  const x = g.x ?? (rtl ? FAR : box.W - box.w - FAR), y = g.y ?? box.H - box.h - ABOVE_BAR
  return { ...g, x: Math.max(EDGE, Math.min(box.W - box.w - EDGE, x)), y: Math.max(EDGE, Math.min(box.H - box.h - EDGE, y)) }
}

export function useFloatPlace(key: string) {
  const el = useRef<HTMLDivElement | null>(null)
  const [place, setState] = useState<Place>(() => readPlace(key))
  const set = useCallback((g: Place, keep = true) => {
    setState(g)
    if (keep) { try { localStorage.setItem(key, JSON.stringify(g)) } catch { /* for this visit only */ } }
  }, [key])
  const clamp = useCallback((g: Place): Place => {
    // offsetParent is null while the player is hidden or is itself fixed in place: the parent it was put in is the box then.
    const r = el.current, parent = (r?.offsetParent ?? r?.parentElement) as HTMLElement | null
    // Nothing is measured yet (not laid out): leave the place alone, and measure again when the sizes come.
    if (!r || !parent || !parent.clientWidth || !parent.clientHeight || !r.offsetWidth) return g
    return clampPlace(g, { W: parent.clientWidth, H: parent.clientHeight, w: r.offsetWidth, h: r.offsetHeight }, document.dir === 'rtl')
  }, [])
  useLayoutEffect(() => {
    const same = (a: Place, b: Place) => a.x === b.x && a.y === b.y && a.alpha === b.alpha
    const fix = () => setState((g) => { const n = clamp(g); return same(g, n) ? g : n })
    fix()
    window.addEventListener('resize', fix)
    // The player and the panel change size without the window doing so (full screen, a page of keys): keep it inside then too.
    const ro = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(fix)
    if (el.current) { ro?.observe(el.current); if (el.current.parentElement) ro?.observe(el.current.parentElement) }
    return () => { window.removeEventListener('resize', fix); ro?.disconnect() }
  }, [clamp])
  /** On the header: a press that isn't on one of its buttons drags the panel. */
  const startDrag = (e: ReactPointer) => {
    if (e.button !== 0 || (e.target as HTMLElement).closest('button')) return
    e.preventDefault()
    const sx = e.clientX, sy = e.clientY, g0 = clamp(place)
    const at = (ev: PointerEvent) => clamp({ ...g0, x: (g0.x ?? 0) + ev.clientX - sx, y: (g0.y ?? 0) + ev.clientY - sy })
    const move = (ev: PointerEvent) => set(at(ev), false)
    const up = (ev: PointerEvent) => { window.removeEventListener('pointermove', move); window.removeEventListener('pointerup', up); window.removeEventListener('pointercancel', up); set(at(ev)) }
    window.addEventListener('pointermove', move)
    window.addEventListener('pointerup', up)
    window.addEventListener('pointercancel', up)
  }
  /** On the header (a focusable handle): the arrows move the panel a step. */
  const moveKey = (e: KeyboardEvent) => {
    const d = e.key === 'ArrowLeft' ? [-STEP, 0] : e.key === 'ArrowRight' ? [STEP, 0] : e.key === 'ArrowUp' ? [0, -STEP] : e.key === 'ArrowDown' ? [0, STEP] : null
    if (!d || e.target !== e.currentTarget) return
    e.preventDefault(); e.stopPropagation()
    const g0 = clamp(place)
    set(clamp({ ...g0, x: (g0.x ?? 0) + d[0], y: (g0.y ?? 0) + d[1] }))
  }
  const cycleAlpha = () => set({ ...place, alpha: ALPHAS[(ALPHAS.indexOf(place.alpha) + 1) % ALPHAS.length] })
  // Physical left and top on purpose: a place someone dragged it to is a place on the screen, whatever the language.
  // Until it is measured it sits at the default spot by the stylesheet's own rules, in view, never hidden.
  const at: CSSProperties = place.x === null || place.y === null ? { insetInlineEnd: FAR, bottom: ABOVE_BAR } : { left: place.x, top: place.y }
  const style = { position: 'absolute', ...at, '--float-alpha': place.alpha } as CSSProperties
  return { el, style, startDrag, moveKey, cycleAlpha, alpha: place.alpha }
}
