// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Moving the data folder, without the page: whether it may be asked for, and what the server's answers while it moves
// come to. moveModel.test.mjs runs it as it is.
import type { DataChoice, DataLocation, DataMoveProgress, DataTarget } from '../api/client.generated'

/** Only a folder the server has checked, for the choice as it is now, may be moved to. Anything unsure may not. */
export function mayMove(view: DataLocation, choice: DataChoice, checked: { choice: DataChoice; target: DataTarget } | null): boolean {
  if (!view.movable || view.waiting || !checked) return false
  if (checked.choice.choice !== choice.choice || (checked.choice.path ?? '') !== (choice.path ?? '')) return false
  return !checked.target.problem && !checked.target.current && !!checked.target.path
}

export type Moving = {
  phase: 'restarting' | 'copying' | 'done' | 'failed'
  /** Where it goes. */
  to: string
  /** The last move's result as it was before this one was asked for, to tell an old answer from a new one. */
  before: string
  /** The server has gone away, or said it is copying. */
  seen: boolean
  done: number
  total: number
  error?: string
}

export const startMoving = (to: string, view: DataLocation): Moving => ({ phase: 'restarting', to, before: JSON.stringify(view.last ?? null), seen: false, done: 0, total: 0 })

/** What one answer to "how far is it" means. null: the server didn't answer. */
export function moveStep(state: Moving, answer: DataMoveProgress | null): Moving {
  if (state.phase === 'done' || state.phase === 'failed') return state
  if (!answer) return { ...state, phase: 'restarting', seen: true }
  if (answer.moving) return { ...state, phase: 'copying', seen: true, done: answer.done ?? 0, total: answer.total ?? 0 }
  if (answer.path === state.to) return { ...state, phase: 'done' }
  const last = answer.last
  const news = !!last && JSON.stringify(last) !== state.before
  if (news && !last.ok) return { ...state, phase: 'failed', error: last.error }
  // It was away and is back with the data where it was.
  if (state.seen && answer.path) return { ...state, phase: 'failed', error: last?.error }
  // It hasn't started again yet.
  return state
}
