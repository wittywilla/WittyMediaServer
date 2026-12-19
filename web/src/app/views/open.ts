// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Opening a view for what it gives (a dialog, such as one that gives folders): the opener waits for the view's
// close(result). The view's page is an address like any other, so what it is waited for by travels in the history
// entry's state as an id, and the result is handed over here.

import type { NavigateFunction } from 'react-router-dom'
import { viewPath } from './bridge'

const openers = new Map<string, (result: unknown) => void>()

/** The history state's key for it. */
export const OPENER = 'wittyViewOpener'

/** Opens a view and waits for what it closes with: undefined when it closed, or went away, without giving anything. */
export function openView(nav: NavigateFunction, module: string, view: string, params?: Record<string, unknown>): Promise<unknown> {
  const id = Math.random().toString(36).slice(2) + Date.now().toString(36)
  return new Promise((resolve) => {
    openers.set(id, resolve)
    nav(viewPath(module, view, params), { state: { [OPENER]: id } })
  })
}

/** Hands a view's result to whoever opened it, once. Nothing happens for a view nobody waits for. */
export function giveResult(id: unknown, result: unknown) {
  if (typeof id !== 'string') return
  const done = openers.get(id)
  if (!done) return
  openers.delete(id)
  done(result)
}
