// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The rules of the backup page that need no page: which parts go together, what has changed, and how far a job is.

type Part = { id: string; needs: string[] }

/** How much of the whole is done, in whole percent; undefined when the whole isn't known. */
export const percent = (done: number, total: number): number | undefined => (total > 0 ? Math.max(0, Math.min(100, Math.floor((done / total) * 100))) : undefined)

/** The parts chosen that need one which isn't chosen, or isn't there to choose. */
export const lacking = (parts: Part[], chosen: ReadonlySet<string>): Part[] => parts.filter((p) => chosen.has(p.id) && p.needs.some((n) => !chosen.has(n)))

/** Ticks a part together with what it needs, or unticks it together with what needs it. */
export function flip(parts: Part[], chosen: ReadonlySet<string>, id: string, on: boolean): Set<string> {
  const next = new Set(chosen)
  const go = (one: string) => {
    const part = parts.find((p) => p.id === one)
    if (!part || next.has(one) === on) return
    if (on) next.add(one); else next.delete(one)
    for (const other of on ? part.needs : parts.filter((p) => p.needs.includes(one)).map((p) => p.id)) go(other)
  }
  go(id)
  return next
}

type Schedule = { frequency: string; hour: number; weekday: number; keep: number; parts: string[] }

/** Whether two schedules make the same backups at the same times. The day matters only for weekly ones. */
export function sameSchedule(a: Schedule, b: Schedule): boolean {
  if (a.frequency !== b.frequency || a.keep !== b.keep) return false
  if (a.parts.length !== b.parts.length || a.parts.some((p) => !b.parts.includes(p))) return false
  if (a.frequency === 'off') return true
  return a.hour === b.hour && (a.frequency !== 'weekly' || a.weekday === b.weekday)
}

/** What is wrong with a new password typed twice. An empty one is none at all. */
export const passwordProblem = (password: string, again: string, least: number): 'short' | 'different' | undefined => (!password && !again ? undefined : password.length < least ? 'short' : password !== again ? 'different' : undefined)
