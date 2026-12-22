// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the remote does around the page in TV mode: Back and the shoulder buttons by rules.ts, down (or sideways, from a
// menu at the side) from the menu to where focus was left in the tab, and a side menu that opens while focus is in it.
// The arrows elsewhere are tv.ts's, as everywhere in the app.

import { useCallback, useEffect, useMemo, useRef } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import type { Menu } from '../../sdui/screens'
import { focusFirst, OWN_BACK, typing } from '../../tv'
import { backFrom, beside, keyOf, tabAt, tabsOf, type Tab } from './rules'

// Whatever is over the page answers Back itself.
const BUSY = `${OWN_BACK}, .wp-playing, .wp-capture`
const FRAME = '.sdui-frame'

const inMenu = (el: Element | null) => !!el?.closest(FRAME)
// The menu's own stop for the page that is open, else its first.
const current = () => document.querySelector<HTMLElement>(`${FRAME} [aria-current=page]`) ?? document.querySelector<HTMLElement>(`${FRAME} .sdui-frame-stop`)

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
  // Where focus was in each tab, for coming back down to it.
  const left = useRef(new Map<string, HTMLElement>())
  // The menu is to have the focus once the page it goes to is current.
  const toMenu = useRef(false)

  const choose = useCallback((to: Tab) => {
    if (now.current.tab?.id === to.id) { current()?.focus({ preventScroll: true }); window.scrollTo({ top: 0 }); return }
    toMenu.current = true
    void go(to.path, { replace: true })
  }, [go])

  const back = useCallback(() => {
    if ((window.history.state as { idx?: number } | null)?.idx) void go(-1)
    else void go(lastTab.current?.path ?? now.current.tabs[0]?.path ?? '/', { replace: true })
  }, [go])

  // After the frame has drawn the new current entry.
  useEffect(() => {
    if (!toMenu.current) return
    toMenu.current = false
    const id = requestAnimationFrame(() => { window.scrollTo({ top: 0 }); current()?.focus({ preventScroll: true }) })
    return () => cancelAnimationFrame(id)
  }, [pathname])

  useEffect(() => {
    if (!on) return
    const focused = (e: FocusEvent) => {
      const el = e.target as HTMLElement
      if (now.current.tab && el.id !== 'main' && el.closest?.('#main')) left.current.set(location.pathname, el)
      if (now.current.side) now.current.frame.setOpen(inMenu(el))
    }
    const intoPage = () => {
      const was = left.current.get(location.pathname)
      if (!was?.isConnected || !was.getClientRects().length) return focusFirst()
      was.focus({ preventScroll: true })
      was.scrollIntoView({ block: 'nearest' })
      return true
    }
    const pressed = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || document.querySelector(BUSY)) return
      const stop = () => { e.preventDefault(); e.stopImmediatePropagation() }
      const { tabs, tab, frame, side } = now.current
      const target = e.target instanceof Element ? e.target : null
      const menuHas = inMenu(target)
      const into = side ? (frame.rightToLeft ? 'ArrowLeft' : 'ArrowRight') : 'ArrowDown'
      if (e.key === into && menuHas && !frame.listOpen) { if (intoPage()) stop(); return }
      const key = keyOf(e, typing(target))
      if (!key) return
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

  // A page that has just come up starts with something in focus: a remote has nothing to see until then. Pages still
  // loading are looked at again.
  useEffect(() => {
    if (!on) return
    let tries = 0
    const timer = window.setInterval(() => {
      const el = document.activeElement
      const placed = !!el && el !== document.body && el.id !== 'main' && !/^H[1-6]$/.test(el.tagName)
      if (placed || toMenu.current || focusFirst() || ++tries > 40) window.clearInterval(timer)
    }, 150)
    return () => window.clearInterval(timer)
  }, [on, pathname])

  return { tab, back }
}
