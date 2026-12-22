// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Opening a view for what it gives, and waiting for its close(result).
// - A dialog (display: dialog) opens over the page the person is on: openViewDialog adds it to the list ViewDialogs.tsx
//   draws, in the app's own Dialog, and the promise is settled when it closes.
// - A page view is an address like any other: openView goes there with an id in the history entry's state, and the
//   view's page hands the result over by that id (giveResult).
// Nothing here draws anything, so the tests can open and close dialogs themselves.

import type { NavigateFunction } from 'react-router-dom'
import { jsonBytes, LIMITS, misfit, viewPath } from './bridge.ts'

const newId = () => Math.random().toString(36).slice(2) + Date.now().toString(36)

// ---------------------------------------------------------------- page views

const openers = new Map<string, (result: unknown) => void>()

/** The history state's key for it. */
export const OPENER = 'wittyViewOpener'

/** Opens a page view and waits for what it closes with: undefined when it closed, or went away, without giving anything. */
export function openView(nav: NavigateFunction, module: string, view: string, params?: Record<string, unknown>): Promise<unknown> {
  const id = newId()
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

// ---------------------------------------------------------------- dialogs

/** A dialog view that is open, the last one on top. */
export type OpenDialog = { id: string; module: string; view: string; params: Record<string, unknown> }

let dialogs: OpenDialog[] = []
const settle = new Map<string, (result: unknown) => void>()
const listeners = new Set<() => void>()
const changed = () => { for (const f of [...listeners]) f() }

/**
 * Opens a module's dialog view over the page, with what it is given as hello's params (at most 16 KB). Resolves with
 * what it closes with: undefined when the person closed it without choosing.
 */
export function openViewDialog(module: string, view: string, params: Record<string, unknown> = {}): Promise<unknown> {
  if (jsonBytes(params) > LIMITS.openParams) return Promise.reject(misfit('params is more than 16 KB'))
  const id = newId()
  return new Promise((resolve) => {
    settle.set(id, resolve)
    dialogs = [...dialogs, { id, module, view, params }]
    changed()
  })
}

/** Closes a dialog and settles its promise with the result. Closing one that is already gone does nothing. */
export function finishDialog(id: string, result?: unknown) {
  const done = settle.get(id)
  if (!done) return
  settle.delete(id)
  dialogs = dialogs.filter((d) => d.id !== id)
  changed()
  done(result)
}

/** The dialogs open now: the same array until one opens or closes (for useSyncExternalStore). */
export const openDialogs = (): OpenDialog[] => dialogs

/** Hears every dialog that opens or closes. Returns what stops it. */
export function onDialogs(f: () => void): () => void {
  listeners.add(f)
  return () => { listeners.delete(f) }
}
