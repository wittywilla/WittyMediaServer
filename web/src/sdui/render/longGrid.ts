// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A long grid of cards has only the rows near the window on the page. The others keep their height as one empty box, so
// thousands of titles scroll on a weak computer, and nothing on the page moves when they come and go.

import { useCallback, useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react'
import { flushSync } from 'react-dom'
import { near, type Part } from './longGridModel'

/** Rows kept or left out together. */
const ROWS = 4
/** With no more cards than this, all of them are on the page. */
const LONG = 120

type Shown = { per: number; parts: Part[] }

const grids = new Set<(id: string) => boolean>()
/** Puts a card that was left out on the page, for whatever is about to go to it. */
export function bringCard(id: string) { for (const g of grids) if (g(id)) return }

/** What of a grid's cards to draw: runs of cards, and between them the height of what is left out. null: all of them. */
export function useNearCards(box: RefObject<HTMLElement | null>, ids: string[], cols: number, on: boolean): Shown | null {
  const long = on && ids.length > LONG
  const [shown, setShown] = useState<Shown | null>(() => (long ? { per: Math.max(1, cols) * ROWS, parts: [{ from: 0, to: 3 * Math.max(1, cols) * ROWS }] } : null))
  const heights = useRef(new Map<number, number>())
  const made = useRef('')
  const now = useRef(ids)
  now.current = ids
  // The card something is about to go to, and until when it is held for that.
  const wanted = useRef({ at: -1, until: 0 })

  const look = useCallback(() => {
    const el = box.current
    if (!el) return
    const style = getComputedStyle(el)
    // A look that draws the grid as a list in columns has no rows of cards to leave out: there the browser skips what is
    // far away by itself (sdui.css, .sdui-grid.long).
    if (style.display !== 'grid') { setShown(null); return }
    const tracks = Math.max(1, style.gridTemplateColumns.split(' ').length), gap = parseFloat(style.rowGap) || 0
    const per = tracks * ROWS, size = per + ' ' + el.clientWidth
    if (size !== made.current) { made.current = size; heights.current.clear() }
    const drawn = [...el.children].filter((c): c is HTMLElement => c instanceof HTMLElement && c.dataset.at !== undefined)
    // A block's height is from its first card's top to its last card's foot.
    const first = new Map<number, HTMLElement>(), last = new Map<number, HTMLElement>()
    for (const c of drawn) { const b = Math.floor(Number(c.dataset.at) / per); if (!first.has(b)) first.set(b, c); last.set(b, c) }
    let held = -1
    for (const [b, f] of first) {
      const l = last.get(b)!
      const whole = Number(f.dataset.at) === b * per && Number(l.dataset.at) === Math.min((b + 1) * per, now.current.length) - 1
      if (whole) heights.current.set(b, l.getBoundingClientRect().bottom - f.getBoundingClientRect().top)
    }
    const focused = document.activeElement?.closest<HTMLElement>('[data-at]')
    if (focused && focused.parentElement === el) held = Math.floor(Number(focused.dataset.at) / per)
    const want = performance.now() < wanted.current.until ? wanted.current.at : -1
    const parts = near({ count: now.current.length, per, gap, top: el.getBoundingClientRect().top, room: window.innerHeight, heights: heights.current, keep: [held, want < 0 ? -1 : Math.floor(want / per)] })
    setShown((was) => (was && was.per === per && JSON.stringify(was.parts) === JSON.stringify(parts) ? was : { per, parts }))
  }, [box])

  // Before the page is painted, and again once what came in has its real height.
  useLayoutEffect(() => { if (long) look(); else setShown(null) }, [long, look, ids.length, cols])
  useLayoutEffect(() => { if (long && shown) look() }, [shown]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (!long) return
    let asked = 0
    const soon = () => { asked ||= requestAnimationFrame(() => { asked = 0; look() }) }
    const bring = (id: string) => {
      const at = now.current.indexOf(id)
      if (at < 0) return false
      wanted.current = { at, until: performance.now() + 1000 }
      flushSync(look)
      return true
    }
    grids.add(bring)
    // Whatever scrolls, the page or a box around the grid: scrolling doesn't rise, so it is heard on the way down.
    window.addEventListener('scroll', soon, { capture: true, passive: true })
    window.addEventListener('resize', soon)
    return () => { cancelAnimationFrame(asked); grids.delete(bring); window.removeEventListener('scroll', soon, { capture: true }); window.removeEventListener('resize', soon) }
  }, [long, look])
  return long ? shown : null
}
