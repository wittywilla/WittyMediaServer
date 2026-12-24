// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A module's view that draws the page's heading itself (ownHeading): the page's buttons lie over its first row, at its
// end. The page says how wide they are (HeadingEnd), and on a phone Customize joins Manage there as one button.
import { createContext, useSyncExternalStore } from 'react'

/** The width of the page's buttons over the view's first row, in pixels: 0 when there are none. */
export const HeadingEnd = createContext(0)

export type OverEntry = { label: string; open: () => void }
/** at: where the buttons stand; more: what Manage takes into its menu; manage: whether a Manage is there to take it. */
/** ways: a library page's ways to the modules that look after it; menu: whether its Manage is there to list them. */
type Over = { at: HTMLElement | null; more: OverEntry | null; manage: boolean; ways: (OverEntry & { id: string })[]; menu: boolean }
let over: Over = { at: null, more: null, manage: false, ways: [], menu: false }
const heard = new Set<() => void>()

export function setOver(part: Partial<Over>) {
  over = { ...over, ...part }
  heard.forEach((fn) => fn())
}
const listen = (fn: () => void) => { heard.add(fn); return () => { heard.delete(fn) } }
export const useOver = () => useSyncExternalStore(listen, () => over, () => over)
