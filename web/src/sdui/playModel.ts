// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What WittyPlay Online's pieces work out, with nothing of the page in it (playModel.test.mjs).

import { CARD_STYLES } from './cardStyles.ts'
import type { Node } from './screens.ts'

// The item the detail panel is about: the one focused, else the first.
export function focusedOf<T extends { id: string }>(items: T[], focusId: string): T | undefined {
  return items.find((c) => c.id === focusId) || items[0]
}

// Whether a search found nothing: a typed search whose every row came back empty.
type Found = { type: string; state?: string; children?: Found[] }
export function foundNothing(root: Found, q: string | null | undefined): boolean {
  if (!q?.trim()) return false
  const rows: Found[] = []
  const walk = (n: Found) => { if (n.type === 'Shelf' || n.type === 'Grid' || n.type === 'List') rows.push(n); else n.children?.forEach(walk) }
  walk(root)
  return rows.every((n) => n.state === 'empty')
}

// The dot for whether someone is about, from the badge their card carries: the tone the catalogue gives it (ok, warn, muted).
export function dotFor(badge: string): 'on' | 'away' | 'off' {
  const tone = CARD_STYLES.person.badgeTones?.[badge]
  return tone === 'ok' ? 'on' : tone === 'warn' ? 'away' : 'off'
}

// The consoles of a games row (each card's props.console), most games first, for the bar over it: none when the row holds fewer than
// two, where a bar would choose nothing.
export function consolesOf(items: Node[]): { name: string; count: number }[] {
  const n = new Map<string, number>()
  for (const it of items) { const c = it.type === 'Card' ? it.props?.console : undefined; if (c) n.set(c, (n.get(c) || 0) + 1) }
  if (n.size < 2) return []
  return [...n].map(([name, count]) => ({ name, count })).sort((a, b) => b.count - a.count || a.name.localeCompare(b.name))
}

// The row's cards on one console, or all of them with none chosen.
export const onConsole = (items: Node[], name: string): Node[] => (name ? items.filter((it) => it.type === 'Card' && it.props?.console === name) : items)

// A row of tabs in someone's own order, without those they hid: those named come first in that order, the rest keep theirs after;
// the tab showing stays, hidden or not.
export function arrangeTabs<T extends { value: string }>(items: T[], order: string[] = [], hidden: string[] = [], showing = ''): T[] {
  const at = new Map(order.map((id, i) => [id, i]))
  return items.map((t, i) => ({ t, k: at.get(t.value) ?? order.length + i }))
    .sort((a, b) => a.k - b.k).map((x) => x.t)
    .filter((t) => t.value === showing || !hidden.includes(t.value))
}
