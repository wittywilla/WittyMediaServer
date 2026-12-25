// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A press felt in the hand, where the browser and the device can (a phone's vibration). Elsewhere it does nothing.
const feel = (pattern: number | number[]) => { try { navigator.vibrate?.(pattern) } catch { /* not allowed here */ } }
/** A key was pressed. */
export const tapFelt = () => feel(10)
/** What was asked didn't happen: two short ones. */
export const refusalFelt = () => feel([30, 60, 30])
