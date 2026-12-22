// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// What an open view takes from a remote and the media keys (witty.controls), and when it may be left: plain rules
// (controls.test.mjs).

export const ACTIONS = ['play', 'pause', 'seek', 'skip', 'stop', 'next', 'previous', 'volume'] as const
export type Action = (typeof ACTIONS)[number]

/** The most words of a list that are read. */
const MOST = 32

/** A view's list as the app keeps it: the words it knows, each once. Anything else is dropped. */
export const actionsOf = (said: unknown): Action[] =>
  Array.isArray(said) ? [...new Set(said.slice(0, MOST).filter((a): a is Action => (ACTIONS as readonly unknown[]).includes(a)))] : []

/** Whether the view takes an action: what it last said, and `before` while it has said nothing since it loaded. */
export const takesAction = (said: readonly Action[] | null, before: boolean, action: Action): boolean =>
  said ? said.includes(action) : before

/** What a remote's command asks of a view; null when it is none of a view's. */
export function actionOfCommand(c: { type: string; positionSec?: number; bySec?: number; level?: number }): { action: Action; value?: number } | null {
  switch (c.type) {
    case 'pause': case 'stop': case 'next': case 'previous': return { action: c.type }
    case 'resume': return { action: 'play' }
    case 'seek':
      if (c.bySec !== undefined) return { action: 'skip', value: c.bySec }
      return c.positionSec === undefined ? null : { action: 'seek', value: c.positionSec }
    case 'volume': return c.level === undefined ? null : { action: 'volume', value: c.level }
    default: return null
  }
}

/** How a view answered stop. Refused and silent (nothing in time) keep it open; anything else closes it. */
export type Stopped = 'close' | 'refused' | 'silent'
export const stoppedBy = (answer: boolean | 'refused' | 'silent'): Stopped => (answer === 'refused' || answer === 'silent' ? answer : 'close')

/** Whether going from one address to another leaves the view: its own history entries have the same address. */
export const leavesView = (from: { pathname: string; search: string }, to: { pathname: string; search: string }): boolean =>
  from.pathname !== to.pathname || from.search !== to.search
