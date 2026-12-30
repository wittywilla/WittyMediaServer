// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useRef, useState } from 'react'
import { useLocation, useNavigationType } from 'react-router-dom'
import { focusFirst, focusIsAnyonesChoice } from './tv'
import { applyPageTitle } from './pageTitle'
import { isBackKey } from './ui/spatial'
import { t } from './i18n'
import { announce, speakThrough } from './announce'

// Accessibility shared by every page: dialogs that hold the keyboard while
// open, page changes announced and focused, and a polite voice for things
// that change on screen without focus moving (the player saying "Paused").

const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]):not([type=hidden]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"]), [contenteditable=true]'
const DIALOGS = '[role=dialog], [role=alertdialog], .modal, .fx'

const visible = (e: Element) => (e as HTMLElement).offsetParent !== null || getComputedStyle(e).position === 'fixed'

// useDialogs: every dialog, whoever made it, gets the same behaviour.
// - announced as a modal dialog, named by its first heading;
// - focus moves into it (unless something inside already took it) and
//   Tab stays inside while it is open;
// - Escape closes it (by its backdrop, as clicking outside does), unless
//   the dialog handled Escape itself;
// - when it closes, focus goes back to what opened it, even inside another dialog.
export function useDialogs() {
  useEffect(() => {
    const opened = new Map<Element, HTMLElement | null>()
    // What had focus outside any dialog: a dialog that focuses a field of its own as
    // it appears has already taken it by the time it's noticed here.
    let outside: HTMLElement | null = null
    const noteFocus = (e: FocusEvent) => { const t = e.target as HTMLElement; if (t?.closest && !t.closest(DIALOGS)) outside = t }
    window.addEventListener('focusin', noteFocus, { passive: true })
    const top = () => [...opened.keys()].filter((d) => d.isConnected && d.matches(DIALOGS)).pop() as HTMLElement | undefined
    const prepare = (d: HTMLElement) => {
      if (opened.has(d)) return
      const active = document.activeElement as HTMLElement | null
      opened.set(d, active && d.contains(active) ? outside : active)
      if (!d.getAttribute('role')) d.setAttribute('role', 'dialog')
      if (!d.hasAttribute('aria-modal')) d.setAttribute('aria-modal', 'true')
      if (!d.hasAttribute('aria-label') && !d.hasAttribute('aria-labelledby')) {
        const h = d.querySelector('h1, h2, h3')
        if (h) { h.id ||= 'dlg-' + Math.random().toString(36).slice(2, 8); d.setAttribute('aria-labelledby', h.id) }
      }
      requestAnimationFrame(() => {
        if (d.contains(document.activeElement)) return
        const first = [...d.querySelectorAll<HTMLElement>('[autofocus], ' + FOCUSABLE)].find(visible)
        ;(first || d).focus({ preventScroll: true })
        if (!first && !d.hasAttribute('tabindex')) d.setAttribute('tabindex', '-1')
      })
    }
    const sweep = () => {
      document.querySelectorAll<HTMLElement>(DIALOGS).forEach((d) => { if (!d.parentElement?.closest(DIALOGS)) prepare(d) })
      for (const [d, back] of opened) {
        if (d.isConnected && d.matches(DIALOGS)) continue
        opened.delete(d)
        // Back to what opened it: on the page, or in the dialog underneath (a picker
        // stacked over the edit dialog returns to its Change button).
        const under = top()
        if (back?.isConnected && (!under || under.contains(back))) back.focus({ preventScroll: true })
      }
    }
    const mo = new MutationObserver(sweep)
    // The side drawer stays in the page and only takes the role of a dialog while it's open.
    mo.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ['role'] })
    sweep()
    const keys = (e: KeyboardEvent) => {
      const d = top()
      if (!d) return
      if (e.key === 'Tab') {
        const items = [...d.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(visible)
        if (!items.length) { e.preventDefault(); return }
        const first = items[0], last = items[items.length - 1]
        if (!d.contains(document.activeElement)) { e.preventDefault(); first.focus(); return }
        if (e.shiftKey && document.activeElement === first) { e.preventDefault(); last.focus() }
        else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus() }
      } else if (e.key === 'Escape' || isBackKey(e) || (e.key === 'Backspace' && !(e.target as HTMLElement)?.matches?.('input, textarea, select, [contenteditable=true]'))) {
        // A dialog that uses the key for itself, as a file manager goes up a folder with Backspace, stays open.
        const handled = e.defaultPrevented
        if (e.key !== 'Escape') e.preventDefault()
        // Let the dialog's own handlers run first; close by the backdrop if
        // nothing did (a still-open dialog after this tick).
        setTimeout(() => {
          if (handled || (e.key === 'Escape' && e.defaultPrevented) || !d.isConnected) return
          const backdrop = d.closest('.modal-backdrop') as HTMLElement | null
          backdrop?.dispatchEvent(new MouseEvent('click', { bubbles: true }))
        }, 0)
      }
    }
    window.addEventListener('keydown', keys)
    return () => { mo.disconnect(); window.removeEventListener('keydown', keys); window.removeEventListener('focusin', noteFocus) }
  }, [])
}

// Going back returns to the control you left, wherever the keyboard or remote had
// reached: remembered by what it links to or by its own id, per history entry, as
// the page around it is rebuilt. A mouse has no such place to go back to.
const describe = (el: Element) => {
  if (el.id && !el.id.startsWith(':') && !el.id.startsWith('«')) return '#' + CSS.escape(el.id)
  const key = el.getAttribute('data-focus-key')
  if (key) return `[data-focus-key="${CSS.escape(key)}"]`
  const href = el.getAttribute('href')
  return href ? `a[href="${CSS.escape(href)}"]` : ''
}
const focusMemory = new Map<string, string>()

// announce lives apart, so that what the new app shares with this one can use it too.
export { announce }

// Announcer: the live region announce() speaks through, and the page-change
// announcement: after a navigation it reads the new page's heading and moves
// focus to the content, as a full page load would.
export function Announcer() {
  const [msg, setMsg] = useState('')
  const loc = useLocation()
  const navType = useNavigationType()
  const first = useRef(true)
  const entry = useRef(loc.key)
  entry.current = loc.key
  const usingKeys = useRef(false)
  useEffect(() => {
    const keys = () => { usingKeys.current = true }
    const mouse = () => { usingKeys.current = false }
    const remember = (e: FocusEvent) => {
      // The page itself takes focus when it arrives. That's nowhere anyone left, and remembering it would
      // stop a page being come back to from starting on its main action.
      const what = usingKeys.current && e.target instanceof Element && e.target.id !== 'main' ? describe(e.target) : ''
      if (what) focusMemory.set(entry.current, what)
    }
    window.addEventListener('keydown', keys, { passive: true })
    window.addEventListener('pointerdown', mouse, { passive: true })
    window.addEventListener('focusin', remember, { passive: true })
    return () => { window.removeEventListener('keydown', keys); window.removeEventListener('pointerdown', mouse); window.removeEventListener('focusin', remember) }
  }, [])
  useEffect(() => {
    let t: ReturnType<typeof setTimeout>
    return speakThrough((text) => { setMsg(''); clearTimeout(t); t = setTimeout(() => setMsg(text), 60) })
  }, [])
  useEffect(() => {
    if (first.current) { first.current = false; return }
    // A slow server or device can take seconds to draw the page (first-time setup shows a spinner
    // until it knows its steps), so while it's loading it looks again for the heading. Focus moves only
    // if it's still where it was when the address changed, or nowhere: never away from something
    // chosen meanwhile.
    const before = document.activeElement
    const began = performance.now()
    let timer: ReturnType<typeof setTimeout>
    const look = () => {
      if (document.querySelector(DIALOGS)) return
      const main = document.getElementById('main')
      // Full-screen views (the reader, a TV channel, a game) have no #main, but do have a heading.
      const h1 = (main || document).querySelector('h1')?.textContent?.trim()
      // The page's own loading, not a spinner elsewhere (the music player buffering).
      const loading = (main || document).querySelector('.spinner, .loading-box, .skeleton-grid')
      if ((!main || !h1) && loading && performance.now() - began < 6000) { timer = setTimeout(look, 250); return }
      announce(t('{page}, page loaded', { page: h1 || document.title }))
      const active = document.activeElement
      // A bar that keeps the focus when it changes the page (TV mode's tabs) keeps it.
      if (main && (!active || active === document.body || !active.isConnected || (active === before && !main.contains(active) && !active.closest('[data-keep-focus]')))) main.focus({ preventScroll: true })
    }
    timer = setTimeout(look, 350)
    // Coming back: the page may still be loading what you left, so look a few times.
    const was = navType === 'POP' && usingKeys.current ? focusMemory.get(loc.key) : undefined
    const looks = [400, 800, 1500, 2500, 4000, 6000, 9000]
    const later: ReturnType<typeof setTimeout>[] = !was ? [] : looks.map((ms) => setTimeout(() => {
      const active = document.activeElement
      if (active && active !== document.body && active !== document.getElementById('main')) return
      const left = document.querySelector<HTMLElement>(was)
      if (left) left.focus()
      // What it left has gone. Across the room there has to be something with the focus all the same.
      else if (ms === looks[looks.length - 1] && document.documentElement.classList.contains('using-controller')) focusFirst()
    }, ms))
    return () => { clearTimeout(timer); later.forEach(clearTimeout) }
  }, [loc.pathname]) // eslint-disable-line react-hooks/exhaustive-deps
  // The window's title names the page by its heading. A page may still be loading what its heading
  // says, so it looks again a little later. The player and the reader name it themselves (ownPageTitle).
  useEffect(() => {
    const name = () => applyPageTitle(document.getElementById('main')?.querySelector('h1')?.textContent?.trim() || '')
    const looks = [350, 1500, 4000, 9000].map((ms) => setTimeout(name, ms))
    return () => looks.forEach(clearTimeout)
  }, [loc.pathname])
  // Across the room nothing shows where you are until something has the focus, so a page starts
  // on its main action. It looks a few times, as a page may still be loading what it's going to show.
  useEffect(() => {
    if (!document.documentElement.classList.contains('using-controller') || (navType === 'POP' && focusMemory.get(loc.key))) return
    const arrived = performance.now()
    // A cheap TV can take seconds to load a page.
    const tries = [500, 1000, 2000, 3500, 6000].map((ms) => setTimeout(() => {
      if (!focusIsAnyonesChoice(document.activeElement, arrived)) focusFirst()
    }, ms))
    return () => tries.forEach(clearTimeout)
  }, [loc.pathname]) // eslint-disable-line react-hooks/exhaustive-deps
  return <div className="sr-only" role="status" aria-live="polite" aria-atomic="true">{msg}</div>
}
