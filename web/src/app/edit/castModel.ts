// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The cast and crew as they are edited, apart from the dialog (castModel.test.mjs). The cast and the crew are ordered
// apart: cast and guests come first, then crew.

import type { TitleCredit, TitleCreditInput, TitleCreditRole } from '../api/client.generated'

export type CastLine = { key: number; personId?: string; name: string; role: TitleCreditRole; character: string; job: string; department: string }

export const isCrew = (role: TitleCreditRole) => role === 'crew'

const grouped = (lines: CastLine[]) => [...lines.filter((l) => !isCrew(l.role)), ...lines.filter((l) => isCrew(l.role))]

export const linesOf = (credits: TitleCredit[]): CastLine[] =>
  grouped(credits.map((c, i) => ({ key: i, personId: c.personId, name: c.name, role: c.role, character: c.character ?? '', job: c.job ?? '', department: c.department ?? '' })))

export const newLine = (lines: CastLine[], role: TitleCreditRole): CastLine[] =>
  grouped([...lines, { key: lines.reduce((n, l) => Math.max(n, l.key), -1) + 1, name: '', role, character: '', job: '', department: '' }])

/** Changing a line; one that goes over to the other group goes to that group's end. */
export function changed(lines: CastLine[], key: number, to: Partial<CastLine>): CastLine[] {
  const was = lines.find((l) => l.key === key)
  if (!was) return lines
  const now = { ...was, ...to }
  return isCrew(was.role) === isCrew(now.role) ? lines.map((l) => (l === was ? now : l)) : grouped([...lines.filter((l) => l !== was), now])
}

/** Where a line's neighbour in its own group is, one step up (-1) or down (1); -1 where there is none. */
export function neighbour(lines: CastLine[], at: number, step: -1 | 1): number {
  const to = at + step
  return to >= 0 && to < lines.length && isCrew(lines[to].role) === isCrew(lines[at].role) ? to : -1
}

export function moved(lines: CastLine[], at: number, step: -1 | 1): CastLine[] {
  const to = neighbour(lines, at, step)
  if (to < 0) return lines
  const next = [...lines]
  ;[next[at], next[to]] = [next[to], next[at]]
  return next
}

/** What is sent: the whole list, each line with only what goes with its role. */
export const inputOf = (lines: CastLine[]): TitleCreditInput[] => lines.map((l) => ({
  ...(l.personId ? { personId: l.personId } : {}),
  name: l.name.trim(),
  role: l.role,
  ...(isCrew(l.role)
    ? { ...(l.job.trim() ? { job: l.job.trim() } : {}), ...(l.department.trim() ? { department: l.department.trim() } : {}) }
    : l.character.trim() ? { character: l.character.trim() } : {}),
}))
