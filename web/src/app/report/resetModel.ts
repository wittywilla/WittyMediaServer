// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What a reset needs before it may be asked for.
export const RESET_WORD = 'RESET'

/** Not while one can't run or one already waits, and only with the word typed exactly. */
export const mayReset = (view: { blocked?: string; pending?: unknown }, typed: string): boolean => !view.blocked && !view.pending && typed === RESET_WORD
