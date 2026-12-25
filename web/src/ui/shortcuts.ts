// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The app-wide keys of the one input model (docs/plans/DESIGN-2.md section 3), answered the same whatever sent
// them: a keyboard, or a game pad whose buttons tv.ts presses as these keys. The rules for what a key means are in
// inputModel.ts; this does it to the page. The keys of the page's own navigation (arrows, Enter) are tv.ts's.
import { HELP_EVENT } from './KeyHelp.event'
import { shortcut, type Action } from './inputModel'
import { focusNextZone, focusZone, rememberZones, zoneOf } from './zones'

const typingIn = (el: Element | null) => {
  if (!el) return false
  const t = el.tagName
  if (t === 'TEXTAREA' || (el as HTMLElement).isContentEditable) return true
  return t === 'INPUT' && !['button', 'checkbox', 'radio', 'submit', 'reset', 'range'].includes((el as HTMLInputElement).type)
}
const shown = (el: HTMLElement) => el.getClientRects().length > 0 && !el.closest('[inert], [aria-hidden="true"]')
// Whatever is open as a dialog, menu or the full-screen player has the keys; the app-wide ones wait.
const BUSY = '[role=dialog], [role=alertdialog], [role=menu], .modal, .picker-backdrop, .player:not(.mini):not(.inline), .dp:not(.mini), .reader, .wp-playing, .wp-capture'

// The search field: marked data-app-search, as its aria-label is in the app's language (English "Search" still found).
function search(): boolean {
  const field = Array.from(document.querySelectorAll<HTMLInputElement>('.topbar .search input, input[type=search][data-app-search], input[type=search][aria-label=Search]')).find(shown)
  if (field) { field.focus(); field.select(); return true }
  // The bar's own entry first, then whatever leads there: the server's menu draws it as a plain link.
  const all = Array.from(document.querySelectorAll<HTMLElement>('a[href="/search"]'))
  const link = all.find((a) => shown(a) && a.matches('[data-nav-zone="bar"] a, .tvm-pill, [data-tab]')) || all.find(shown)
  if (link) { link.click(); return true }
  // A menu that keeps Search folded away still has its link; without any (signed out, a bare page) the key is not ours.
  if (!all.length) return false
  all[0].click()
  return true
}

// The bar's entries, in order, and the one that is current: the previous or next tab.
function stepBar(step: -1 | 1): boolean {
  // In an open panel with tabs of its own (a game's settings), LB and RB switch those.
  const dialogs = Array.from(document.querySelectorAll<HTMLElement>('[role=dialog]')).filter(shown)
  const inner = dialogs[dialogs.length - 1]?.querySelector<HTMLElement>('[role=tablist]')
  if (inner) {
    const tabs = Array.from(inner.querySelectorAll<HTMLElement>('[role=tab]')).filter(shown)
    const at = tabs.findIndex((t) => t.getAttribute('aria-selected') === 'true')
    const to = tabs[at + step]
    if (at < 0 || !to) return true
    to.click(); to.focus(); to.scrollIntoView({ block: 'nearest', inline: 'center' })
    return true
  }
  const links = Array.from(document.querySelectorAll<HTMLAnchorElement>('[data-nav-zone="bar"] a[href]')).filter((a) => shown(a) && !a.matches('.brand, .top-brand, [data-nav-nostep]'))
  const i = links.findIndex((a) => a.getAttribute('aria-current') === 'page' || a.classList.contains('active'))
  const to = links[i + step]
  if (i < 0 || !to) return false
  to.click()
  return true
}

// Options: what a right click would do on the thing in focus; failing that, the screen's own options button;
// failing that, the Dock, where a screen's options always are.
function options(): boolean {
  const cur = document.activeElement as HTMLElement | null
  if (cur && cur !== document.body && zoneOf(cur) !== 'bar' && !cur.closest('.dock')) {
    const r = cur.getBoundingClientRect()
    const ev = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: r.left + r.width / 2, clientY: r.top + r.height / 2 })
    if (!cur.dispatchEvent(ev)) return true // something answered and kept it
  }
  const btn = Array.from(document.querySelectorAll<HTMLElement>('[data-tv-options]')).find(shown)
  if (btn) { btn.click(); return true }
  return focusZone('dock')
}

const reduced = () => typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches

// A pad's LT and RT page the page (a keyboard's Page keys do it by themselves, and aren't taken).
function pageStage(dir: 1 | -1) {
  window.scrollBy({ top: dir * window.innerHeight * 0.85, behavior: reduced() ? 'auto' : 'smooth' })
}

function top() {
  window.scrollTo({ top: 0, behavior: reduced() ? 'auto' : 'smooth' })
  const first = document.querySelector<HTMLElement>('#main [data-tv-first], #main .btn.primary, #main a[href], #main button')
  if (first && shown(first)) first.focus({ preventScroll: true })
}

export function runAction(a: Action, e: KeyboardEvent): boolean {
  switch (a) {
    case 'search': return search()
    case 'layout': window.dispatchEvent(new Event('wms:layout-editor')); return true
    case 'help': window.dispatchEvent(new Event(HELP_EVENT)); return true
    case 'tabPrev': return stepBar(-1)
    case 'tabNext': return stepBar(1)
    case 'options': return options()
    case 'dock': {
      // A screen that keeps its Dock behind a button (TV mode's guide: Shortcuts) opens it with this key instead.
      const toggle = Array.from(document.querySelectorAll<HTMLElement>('[data-dock-toggle]')).find(shown)
      if (toggle && !document.activeElement?.closest('[data-dock-close]')) { toggle.click(); return true }
      return focusNextZone()
    }
    case 'top': top(); return true
    case 'pageUp': case 'pageDown':
      // Only a pad's synthetic press: a real Page key scrolls the page itself, and in a bar it switches tabs (TvFrame).
      if (e.isTrusted || zoneOf(document.activeElement) === 'bar') return false
      pageStage(a === 'pageDown' ? 1 : -1)
      return true
    case 'back':
      // From the Dock, Back returns to the Stage (the Back ladder's second step); the rest is the page's.
      if (zoneOf(document.activeElement) === 'dock' && !document.querySelector(BUSY)) {
        // A Dock that a button opened closes again, back to that button.
        const toggle = document.activeElement?.closest('[data-dock-close]') ? Array.from(document.querySelectorAll<HTMLElement>('[data-dock-toggle]')).find(shown) : undefined
        if (toggle) { toggle.click(); return true }
        return focusZone('stage') || focusZone('bar')
      }
      return false
    default: return false
  }
}

let installed = false
export function installShortcuts() {
  if (installed) return
  installed = true
  rememberZones()
  window.addEventListener('keydown', (e) => {
    if (e.defaultPrevented) return
    const a = shortcut(e, typingIn(e.target as Element | null))
    if (!a) return
    // Search and help are wanted even from the page behind nothing; with a dialog or the player open the keys are
    // theirs, except Ctrl+K and ?; the player's bar (.pb) has a list of its own keys, and ? opens that one.
    if (document.querySelector(BUSY) && (a !== 'help' || document.querySelector('.pb'))) return
    if (a === 'back' && !(e.target as Element | null)?.closest?.('[data-nav-zone="dock"]')) return
    if (runAction(a, e)) { e.preventDefault(); e.stopImmediatePropagation() }
  }, true)
}
