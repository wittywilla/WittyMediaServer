// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What forms and controls work out, with nothing of the page in it (forms.test.mjs).
import type { Action, Control } from './screens'


// The action a changed control runs outside a Form: the row's own, with the new value added to its params (a switch's, a tick
// box's or a radio's is already there).
export const withValue = (a: Action | undefined, c: Control, v: unknown): Action | undefined =>
  a && (c.type === 'switch' || c.type === 'check' || c.type === 'radio' ? a : { ...a, params: { ...(a.params || {}), value: v } })

// What Save runs: the Form's command with every named control's value under its name.
export const saveAction = (a: Action | undefined, values: Record<string, unknown>): Action | undefined => a && { ...a, params: { ...(a.params || {}), ...values } }
