// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What a page offers to choose beside the order of its sections: which rows have cards of a size, and which strips of
// tabs have one that can open first. Read from the drawn page; pure.

import type { Document, PersonalInfo } from '../../sdui/screens'

export type Sized = { id: string; title: string }
export type Tabbed = { id: string; title: string; tabs: { id: string; label: string }[] }

export function choicesOf(root: Document['root'], sections: PersonalInfo['sections']): { sized: Sized[]; tabbed: Tabbed[] } {
  const names = new Map((sections ?? []).map((s) => [s.id, s.title]))
  const sized: Sized[] = [], tabbed: Tabbed[] = []
  const walk = (n: Document['root']) => {
    const props = (n.props ?? {}) as { title?: string; cardSize?: string; label?: string }
    const title = names.get(n.id) || props.title || ''
    if ((n.type === 'Shelf' || n.type === 'Grid' || n.type === 'Carousel') && props.cardSize && title) sized.push({ id: n.id, title })
    if (n.type === 'Tabs' || n.type === 'CrossBar') {
      const tabs = (n.children ?? []).filter((c) => c.type === 'Tab').map((c) => ({ id: c.id, label: (c.props as { label?: string } | undefined)?.label || c.id }))
      if (tabs.length > 1) tabbed.push({ id: n.id, title, tabs })
    }
    for (const c of n.children ?? []) walk(c)
  }
  walk(root)
  return { sized, tabbed }
}
