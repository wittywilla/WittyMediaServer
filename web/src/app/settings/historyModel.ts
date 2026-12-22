// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Who may see and forget a watch history, and its pages put together (historyModel.test.mjs). Pure. The server decides;
// this only keeps the app from offering it. A role that isn't known gets the narrower answer.
import type { Role } from '../api/client.generated'
import { canLimit, isGrownUp } from '../people/rules.ts'

/** Forgetting one's own is for grown ups: a child's record is for whoever looks after them to forget. */
export const mayForgetOwn = (role: Role) => isGrownUp(role)

/** Another's history is only a kids' or guest profile's, and only for whoever looks after it. */
export const mayReadTheirs = (me: { id: string; role: Role }, them: { id: string; role: Role }) =>
  (them.role === 'kids' || them.role === 'guest') && canLimit(me, them)

/** The next page after what is shown. An entry is one title on one day, and is listed once. */
export function withPage<T extends { day: string; itemId: string }>(had: T[], page: T[]): T[] {
  const seen = new Set(had.map((e) => e.day + ' ' + e.itemId))
  return [...had, ...page.filter((e) => !seen.has(e.day + ' ' + e.itemId))]
}
