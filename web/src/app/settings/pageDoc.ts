// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The rules of arranging a stored page or the menu: what its entries are called, and the document that is saved.
// Nothing is drawn here.

export type Doc = Record<string, unknown>
export type Entry = Record<string, unknown> & { id: string }

/** A page keeps its sections, the menu its items. */
export const listKey = (page: string): 'items' | 'sections' => (page === 'menu' ? 'items' : 'sections')

export const entriesOf = (doc: Doc | undefined, page: string): Entry[] => {
  const list = doc?.[listKey(page)]
  return Array.isArray(list) ? list.filter((e): e is Entry => !!e && typeof e === 'object' && typeof (e as Entry).id === 'string') : []
}

const word = (v: unknown) => (typeof v === 'string' ? v : '')

export function entryName(e: Entry): string {
  const props = (e.props ?? {}) as Record<string, unknown>
  return word(e.label) || word(props.title) || word(props.text) || word(e.page) || word(e.screen) || e.id
}

export const entryKind = (e: Entry): string => word(e.component) || word(e.type)

/** The document with its entries in this order, without those left out. Everything else of it stays. */
export function arranged(doc: Doc, page: string, order: string[], out: Set<string>): Doc {
  const by = new Map(entriesOf(doc, page).map((e) => [e.id, e]))
  return { ...doc, [listKey(page)]: order.filter((id) => !out.has(id)).flatMap((id) => by.get(id) ?? []) }
}
