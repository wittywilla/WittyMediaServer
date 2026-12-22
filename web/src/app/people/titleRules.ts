// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The titles named one by one in an account's limits, apart from the page (titleRules.test.mjs).

import type { LimitTitles } from '../api/client.generated'

export type List = keyof LimitTitles
export type Exceptions = { allowed: LimitTitles; blocked: LimitTitles }
export type Rule = '' | 'allowed' | 'blocked'

export const ruleOf = (x: Exceptions, list: List, id: string): Rule => (x.blocked[list]?.includes(id) ? 'blocked' : x.allowed[list]?.includes(id) ? 'allowed' : '')

/** A title is in one of the two at most, or neither. */
export function withRule(x: Exceptions, list: List, id: string, rule: Rule): Exceptions {
  const set = (side: 'allowed' | 'blocked') => {
    const others = (x[side][list] ?? []).filter((v) => v !== id)
    const next = { ...x[side], [list]: rule === side ? [...others, id] : others }
    if (!next[list]?.length) delete next[list]
    return next
  }
  return { allowed: set('allowed'), blocked: set('blocked') }
}

export const namesAny = (t: LimitTitles) => !!(t.itemIds?.length || t.showIds?.length || t.collectionIds?.length)
