// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the app does with what the frame says (Frame::pick's action), and what it keeps between the frame's
// layouts (the current entry, the clock): plain functions, so they are tested without a browser.

import { safeLink } from '../../safeLink.ts'
import { plan } from '../routes.ts'
import type { Action, Menu } from '../screens'
import { currentEntry } from './inputs.ts'

export type Doer = { go: (to: string) => void; back: () => void; open: (url: string) => void }

// Carries out a chosen entry's action as a page's own would be. An address the server names to open is opened only
// when it is a web address (safeLink), in a new window that can't reach back to this one.
export function act(a: Action | null | undefined, d: Doer): void {
  const step = plan(a || undefined)
  if (step.do === 'go' || step.do === 'layer') d.go(step.to)
  else if (step.do === 'back') d.back()
  else if (step.do === 'open') { const url = safeLink(step.url); if (url) d.open(url) }
}

// Where an entry links to, for a link's address (opening it in a new tab, copying it): only a place in this app.
export function hrefFor(a: Action | null | undefined): string | undefined {
  const step = plan(a || undefined)
  return step.do === 'go' || step.do === 'layer' ? step.to : undefined
}

// What the frame shows now (FrameState): the app keeps it, and Frame.pick changes it.
export type FrameState = { current: string; route: string; open: boolean; drawer: number | null; more: boolean; group: string; clock: string; scrolled: boolean; corner: { label: string; to: string; place?: [number, number]; moving?: boolean } | null; dock: number }

// The address changed: its entry becomes the current one, and More or a group opened by hand closes.
export function followAddress(s: FrameState, menu: Menu | null, pathname: string, search: string): FrameState {
  const current = currentEntry(menu, pathname), route = pathname + search
  return s.current === current && s.route === route && !s.more && !s.group ? s : { ...s, current, route, more: false, group: '' }
}

// The clock the frame shows, in this person's way of writing the time.
export const clockAt = (d: Date) => d.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' })
// How long until the clock next changes: the start of the next minute, so it never shows a minute late.
export const untilNextMinute = (d: Date) => 60000 - (d.getSeconds() * 1000 + d.getMilliseconds()) + 20
