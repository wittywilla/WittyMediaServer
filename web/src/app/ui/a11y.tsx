// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useLayoutEffect, useRef } from 'react'
import { isBackKey } from '../../ui/spatial'

// What the old app's a11y.tsx does for pages and dialogs, without what it needs from the old app (the TV's focus, the
// theme): dialogs hold the keyboard while open, a page change moves focus to the new page's heading, and the window's
// title names the page.

const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]):not([type=hidden]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'
const DIALOGS = '[role=dialog], [role=alertdialog]'
const visible = (e: Element) => (e as HTMLElement).offsetParent !== null || getComputedStyle(e).position === 'fixed'

/**
 * Every dialog, whoever made it, gets the same behaviour: focus moves into it, Tab stays inside, Escape or Back closes it
 * (through its backdrop, as clicking outside does, unless it handled the key itself), and focus goes back to what opened it.
 * Mounted once, by the app.
 */
export function useDialogs() {
  useEffect(() => {
    const opened = new Map<Element, HTMLElement | null>()
    // What had focus outside any dialog: a dialog that focuses a field of its own as it appears has taken it already.
    let outside: HTMLElement | null = null
    const noteFocus = (e: FocusEvent) => { const target = e.target as HTMLElement; if (target?.closest && !target.closest(DIALOGS)) outside = target }
    window.addEventListener('focusin', noteFocus, { passive: true })
    const top = () => [...opened.keys()].filter((d) => d.isConnected && d.matches(DIALOGS)).pop() as HTMLElement | undefined
    const prepare = (d: HTMLElement) => {
      if (opened.has(d)) return
      const active = document.activeElement as HTMLElement | null
      opened.set(d, active && d.contains(active) ? outside : active)
      requestAnimationFrame(() => {
        if (d.contains(document.activeElement)) return
        // The dialog's own first control, not the button that closes it, which is always first in the page.
        const all = [...d.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(visible)
        const first = all.find((e) => !e.closest('.ui-dialog-head')) ?? all[0]
        if (!first) d.tabIndex = -1
        ;(first || d).focus({ preventScroll: true })
      })
    }
    const sweep = () => {
      document.querySelectorAll<HTMLElement>(DIALOGS).forEach((d) => prepare(d))
      for (const [d, back] of opened) {
        if (d.isConnected && d.matches(DIALOGS)) continue
        opened.delete(d)
        const under = top()
        if (back?.isConnected && (!under || under.contains(back))) back.focus({ preventScroll: true })
      }
    }
    const watch = new MutationObserver(sweep)
    watch.observe(document.body, { childList: true })
    sweep()
    const keys = (e: KeyboardEvent) => {
      const d = top()
      if (!d) return
      if (e.key === 'Tab') {
        const items = [...d.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(visible)
        if (!items.length) { e.preventDefault(); return }
        const first = items[0], last = items[items.length - 1]
        if (!d.contains(document.activeElement)) { e.preventDefault(); first.focus() }
        else if (e.shiftKey && document.activeElement === first) { e.preventDefault(); last.focus() }
        else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus() }
      } else if (e.key === 'Escape' || isBackKey(e)) {
        // The dialog's own handlers run first: a dialog still open after this turn is closed by its backdrop.
        setTimeout(() => {
          if (e.defaultPrevented || !d.isConnected) return
          ;(d.closest('.modal-backdrop') as HTMLElement | null)?.dispatchEvent(new MouseEvent('click', { bubbles: true }))
        }, 0)
      }
    }
    window.addEventListener('keydown', keys)
    return () => { watch.disconnect(); window.removeEventListener('keydown', keys); window.removeEventListener('focusin', noteFocus) }
  }, [])
}

/**
 * After the page changes, moves focus to the new page's heading, as a full page load would start there, and for a screen
 * reader says where it is. A page that is still loading has no heading yet, so it is looked for a few times. Not on the
 * first page of a visit unless `first` is set (a page the person had already chosen to be on), and never away from a
 * dialog. `place` returns to where the page was left, after going back (place.ts): the heading is only gone to when that
 * can't be done.
 */
export function useHeadingFocus(key: string, first = false, place: (() => boolean) | null = null) {
  const started = useRef(false)
  useEffect(() => {
    if (!started.current) { started.current = true; if (!first) return }
    const began = performance.now()
    let timer = 0
    let had: HTMLElement | null = null
    const look = () => {
      if (document.querySelector(DIALOGS)) return
      // A field of the page that has the cursor keeps it: a password asked for, or a search being typed. So does a person
      // on "Who's watching?": one OK on a remote signs them in.
      if (document.activeElement?.matches('#main input, #main textarea, #main select, #main .who-tile')) return
      if (place && performance.now() - began < 2500) {
        if (!place()) timer = window.setTimeout(look, 50)
        return
      }
      const heading = document.querySelector<HTMLElement>('#main h1')
      if (heading && heading !== had) {
        heading.tabIndex = -1; heading.focus({ preventScroll: true })
        if (!had) window.scrollTo({ top: 0 })
        had = heading
      }
      // The heading found first may be the last page's, still shown while this one loads: when it goes, taking the focus
      // with it, the new one gets it. Anywhere else the focus is by then, the person put it there.
      if (had?.isConnected && document.activeElement !== had) return
      if (!had?.isConnected && had && document.activeElement !== document.body) return
      if (performance.now() - began < 5000) timer = window.setTimeout(look, 100)
    }
    timer = window.setTimeout(look, 0)
    return () => window.clearTimeout(timer)
  }, [key]) // eslint-disable-line react-hooks/exhaustive-deps
}

// The window's title: the page, then the server.
let site = ''
export const setSiteName = (name: string) => { site = name }

/** Names the window after the page, as the page's heading does. */
export function useTitle(page: string) {
  useLayoutEffect(() => { document.title = page && site && page !== site ? `${page} · ${site}` : page || site }, [page])
}
