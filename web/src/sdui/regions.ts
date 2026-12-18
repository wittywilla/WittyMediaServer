// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The content a page gives the shell's optional regions (document.regions): a status bar's profile, server and
// text, and a circular system dock's destinations. The page showing sets them and takes them away when it goes, so the shell can
// draw them. Nothing here touches the page (regions.test.mjs).
import { useSyncExternalStore } from 'react'
import type { DockEntry, Document, PageRegions } from './screens.ts'


// The page showing, for the app's frame: its regions and whether it wants a frame at all (page.frame).
let shown: Document | undefined
const docListeners = new Set<() => void>()
export function setPageDocument(d: Document | undefined) {
  if (d === shown) return
  shown = d
  docListeners.forEach((l) => l())
}
export const usePageDocument = () => useSyncExternalStore((l) => { docListeners.add(l); return () => { docListeners.delete(l) } }, () => shown, () => undefined)

// How high the page's dock is as drawn at the foot (DockView), for the frame's corner to stand above. 0: none.
let dockHeight = 0
const dockListeners = new Set<() => void>()
export function setPageDock(h: number) {
  const v = Math.round(h)
  if (v === dockHeight) return
  dockHeight = v
  dockListeners.forEach((l) => l())
}
export const usePageDock = () => useSyncExternalStore((l) => { dockListeners.add(l); return () => { dockListeners.delete(l) } }, () => dockHeight, () => 0)

let current: PageRegions | undefined
const listeners = new Set<() => void>()
export function setPageRegions(r: PageRegions | undefined) {
  const empty = !r || (!r.statusBar?.length && !r.systemDock?.length)
  const next = empty ? undefined : r
  if (JSON.stringify(next) === JSON.stringify(current)) return
  current = next
  listeners.forEach((l) => l())
}
export const usePageRegions = () => useSyncExternalStore((l) => { listeners.add(l); return () => { listeners.delete(l) } }, () => current, () => undefined)

// Where the dock's current entry is: the one whose route is the address or a parent of it. A route with a query (a tab of a page,
// ?tab=together) is current only with the same query: the page without it is none of them.
// An entry asking for a query (Together, ?tab=together) wins over a plain one on the same page (Home), whatever their order.
export const dockCurrent = (entries: DockEntry[], pathname: string, search = '') => {
  const have = new URLSearchParams(search)
  const exact = entries.findIndex((e) => {
    const q = e.route.indexOf('?')
    if (q < 0) return false
    return pathname === e.route.slice(0, q) && [...new URLSearchParams(e.route.slice(q + 1))].every(([k, v]) => have.get(k) === v)
  })
  return exact >= 0 ? exact : entries.findIndex((e) => !e.route.includes('?') && (pathname === e.route || pathname.startsWith(e.route + '/')))
}
