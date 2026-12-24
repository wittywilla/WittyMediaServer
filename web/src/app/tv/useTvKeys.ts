// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the remote does around the page in TV mode: Back and the shoulder buttons by rules.ts, down (or sideways, from a
// menu at the side) from the menu to where focus was left in the tab, and a side menu that opens while focus is in it.
// The arrows elsewhere are tv.ts's, as everywhere in the app.

import { useCallback, useEffect, useMemo, useRef } from 'react'
import { useLocation, useNavigate, useNavigationType } from 'react-router-dom'
import type { Menu } from '../../sdui/screens'
import { focusFirst, OWN_BACK, typing } from '../../tv'
import { backFrom, beside, findSpot, keyOf, tabAt, tabsOf, type Spot, type Tab } from './rules'

// Whatever is over the page answers Back itself.
const BUSY = `${OWN_BACK}, .wp-playing, .wp-capture`
const FRAME = '.sdui-frame'

const inMenu = (el: Element | null) => !!el?.closest(FRAME)
// The menu's own stop for the page that is open, else its first.
const current = () => document.querySelector<HTMLElement>(`${FRAME} [aria-current]`) ?? document.querySelector<HTMLElement>(`${FRAME} .sdui-frame-stop`)

// The page's controls, in order, and what each says it is: enough to find one again after the page is drawn anew.
const CONTROLS = 'a[href], button:not([disabled]), summary, input:not([disabled]):not([type=hidden]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'
const controls = () => Array.from(document.querySelectorAll<HTMLElement>(`#main :is(${CONTROLS})`)).filter((el) => !el.hasAttribute('data-nav-skip') && el.getClientRects().length > 0)
const sigOf = (el: HTMLElement) => [el.getAttribute('href'), el.getAttribute('data-sdui-focus'), el.getAttribute('aria-label') || el.textContent?.trim().slice(0, 60)].join('|')

/** A module's view that the page begins with (only the page's own buttons over it before it): focus goes into it. */
function intoView(): boolean {
  const box = document.querySelector<HTMLElement>('#main .view-placed')
  const frame = box?.querySelector('iframe')
  if (!box || !frame || controls().some((el) => !el.closest('.sdui-over') && !box.contains(el) && box.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_PRECEDING)) return false
  frame.focus({ preventScroll: true })
  return document.activeElement === frame
}

/** Focuses where focus was left on a page; false when that control isn't there (yet). */
function restore(spot: Spot | undefined): boolean {
  if (!spot) return false
  const all = controls()
  const el = all[findSpot(all.map(sigOf), spot)]
  if (!el) return false
  el.focus({ preventScroll: true })
  el.scrollIntoView({ block: 'nearest' })
  return true
}

type MenuFrame = { listOpen: boolean; shut: () => void; setOpen: (open: boolean) => void; rightToLeft: boolean }

export function useTvKeys(on: boolean, menu: Menu | null, frame: MenuFrame): { tab: Tab | null; back: () => void } {
  const { pathname } = useLocation()
  const go = useNavigate()
  const tabs = useMemo(() => tabsOf(menu?.items ?? []), [menu])
  const tab = tabAt(tabs, pathname)
  const side = menu?.shell?.nav === 'tvSideMenu'
  // Read by the listener, which stays the same one.
  const now = useRef({ tabs, tab, frame, side })
  now.current = { tabs, tab, frame, side }
  const lastTab = useRef<Tab | null>(tab)
  if (tab) lastTab.current = tab
  // Where focus was on each page, for coming back down to it and for Back.
  const left = useRef(new Map<string, Spot>())
  // The menu is to have the focus once the page it goes to is current.
  const toMenu = useRef(false)
  // TV mode has only just started here, and nothing has been given the focus yet.
  const arriving = useRef(true)
  const how = useNavigationType()

  const choose = useCallback((to: Tab) => {
    if (now.current.tab?.id === to.id) { current()?.focus({ preventScroll: true }); window.scrollTo({ top: 0 }); return }
    toMenu.current = true
    void go(to.path, { replace: true })
  }, [go])

  const back = useCallback(() => {
    if ((window.history.state as { idx?: number } | null)?.idx) void go(-1)
    else void go(lastTab.current?.path ?? now.current.tabs[0]?.path ?? '/', { replace: true })
  }, [go])

  useEffect(() => {
    if (!on) return
    const focused = (e: FocusEvent) => {
      const el = e.target as HTMLElement
      if (el.id !== 'main' && !/^H[1-6]$/.test(el.tagName) && el.closest?.('#main')) {
        const at = controls().indexOf(el)
        if (at >= 0) left.current.set(location.pathname, { sig: sigOf(el), at })
      }
      if (now.current.side) now.current.frame.setOpen(inMenu(el))
    }
    const intoPage = () => intoView() || restore(left.current.get(location.pathname)) || focusFirst()
    const pressed = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.altKey || e.metaKey || (e.ctrlKey && e.key !== '[' && e.key !== ']') || document.querySelector(BUSY)) return
      const stop = () => { e.preventDefault(); e.stopImmediatePropagation() }
      const { tabs, tab, frame, side } = now.current
      const target = e.target instanceof Element ? e.target : null
      // Escape in a field with words in it is the field's: it clears them.
      if (e.key === 'Escape' && target instanceof HTMLInputElement && typing(target) && target.value) return
      const menuHas = inMenu(target)
      const into = side ? (frame.rightToLeft ? 'ArrowLeft' : 'ArrowRight') : 'ArrowDown'
      if (e.key === into && menuHas && !frame.listOpen) { if (intoPage()) stop(); return }
      const key = keyOf(e, typing(target))
      if (!key) return
      // A guide with the bar put away brings it back first (sdui/render/TimeGrid).
      if (key === 'back' && document.documentElement.hasAttribute('data-guide-full')) return
      if (key !== 'back') {
        // In the page these keys page its list (ui/shortcuts.ts); they step between tabs only from the menu.
        if (!tab || !menuHas) return
        stop()
        const to = beside(tabs, tab, key === 'before' ? -1 : 1)
        if (to) choose(to)
        return
      }
      switch (backFrom({ list: frame.listOpen, tab, inMenu: menuHas, first: tabs[0] })) {
        case 'close': stop(); frame.shut(); requestAnimationFrame(() => { if (!inMenu(document.activeElement)) current()?.focus({ preventScroll: true }) }); break
        case 'history': stop(); back(); break
        case 'menu': stop(); choose(tab!); break
        case 'first': stop(); choose(tabs[0]); break
        case 'leave': {
          // To an app that shows this page, if it said where. An Escape nobody took is for the desktop app around the
          // page, which opens its own menu then.
          const out = document.documentElement.dataset.appBack
          if (out) { stop(); window.location.assign(out) } else if (e.key !== 'Escape') stop()
        }
      }
    }
    window.addEventListener('focusin', focused, { passive: true })
    // Before the page-wide keys in tv.ts.
    window.addEventListener('keydown', pressed, true)
    return () => {
      window.removeEventListener('focusin', focused)
      window.removeEventListener('keydown', pressed, true)
      now.current.frame.setOpen(false)
    }
  }, [on, choose, back])

  // A page that has just come up starts with something in focus: a remote has nothing to see until then. A tab chosen
  // from the menu, and the tab TV mode starts on, keep it on their entry in the menu; Back returns to where it was left;
  // any other page starts in the page. Pages and the frame arrive late, and the app moves focus to a new page's heading
  // (ui/a11y), so this is looked at for a few seconds, until the person presses something.
  useEffect(() => {
    if (!on) { arriving.current = true; return }
    const spot = how === 'POP' ? left.current.get(pathname) : undefined
    // OK on a tab leaves focus on it, as the bumpers do.
    if (inMenu(document.activeElement)) toMenu.current = true
    let ticks = 0, placed = false
    const done = () => { window.clearInterval(timer); arriving.current = false; toMenu.current = false }
    const look = () => {
      if (++ticks > 50) return done()
      const { tabs, tab } = now.current
      // The menu says which addresses are tabs.
      if (arriving.current && !tabs.length && ticks < 30) return
      if (document.querySelector(BUSY)) return
      const el = document.activeElement
      const loose = !el || el === document.body || el.id === 'main' || /^H[1-6]$/.test(el.tagName)
      if (toMenu.current || (arriving.current && !!tab)) {
        const stop = current()
        if (!stop) { if (ticks > 30 && loose) focusFirst(); return }
        if (placed && !loose) return
        window.scrollTo({ top: 0 })
        stop.focus({ preventScroll: true })
        placed = true
      } else if (spot) {
        if (placed && !loose) return
        if (restore(spot)) placed = true
        else if (ticks > 20 && loose) focusFirst()
      } else if (loose) focusFirst()
    }
    const timer = window.setInterval(look, 100)
    window.addEventListener('keydown', done, true)
    window.addEventListener('pointerdown', done, true)
    return () => {
      window.clearInterval(timer)
      window.removeEventListener('keydown', done, true)
      window.removeEventListener('pointerdown', done, true)
    }
  }, [on, pathname]) // eslint-disable-line react-hooks/exhaustive-deps

  return { tab, back }
}
