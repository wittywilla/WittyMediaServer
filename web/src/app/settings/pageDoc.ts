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

const HOLE = /\{\w+\}/g

/** An ID as words: "found-movies" reads "Found movies". */
export const idWords = (id: string) => { const s = id.replace(/[-_]+/g, ' ').trim(); return s.charAt(0).toUpperCase() + s.slice(1) }

/** Words with what the server fills in later ({library}, {title}) left open; nothing but that is no name at all. */
export const filled = (text: string): string => (text.replace(HOLE, '').trim() ? text.replace(HOLE, '…') : '')

export function entryName(e: Entry): string {
  const props = (e.props ?? {}) as Record<string, unknown>
  return filled(word(e.label) || word(props.title) || word(props.text) || word(e.page) || word(e.screen)) || idWords(e.id)
}

export const entryKind = (e: Entry): string => word(e.component) || word(e.type)

/** The document with its entries in this order, without those left out. Everything else of it stays. */
export function arranged(doc: Doc, page: string, order: string[], out: Set<string>): Doc {
  const by = new Map(entriesOf(doc, page).map((e) => [e.id, e]))
  return { ...doc, [listKey(page)]: order.filter((id) => !out.has(id)).flatMap((id) => by.get(id) ?? []) }
}

// The catalogue an editor works from (getScreenCatalogue), as far as this editor reads it.
export type Option = { value: string; label: string }
export type PropSpec = { name: string; label?: string; help?: string; type: string; default?: unknown; options?: Option[]; min?: number; max?: number; maxLength?: number; required?: boolean }
export type ComponentSpec = { type: string; label: string; description?: string; authored?: boolean; data?: string; accepts?: string[]; props?: PropSpec[] }
export type SourceSpec = { type: string; label: string; description?: string; params?: PropSpec[]; pageKinds?: string[] }
export type Catalogue = { components: ComponentSpec[]; sources: SourceSpec[] }
export type Preset = { id: string; label: string; description?: string; kind: 'page' | 'section'; pageKinds?: string[] }

/** The catalogue with what the modules that are on add to it, each name once. */
export function catalogueOf(said: unknown): Catalogue {
  const all = (said ?? {}) as { components?: ComponentSpec[]; sources?: SourceSpec[]; modules?: Partial<Catalogue>[] }
  const merged = <T extends { type: string }>(own: T[] | undefined, more: (T[] | undefined)[]) =>
    [...new Map([...(own ?? []), ...more.flatMap((m) => m ?? [])].map((x) => [x.type, x])).values()]
  const modules = all.modules ?? []
  return { components: merged(all.components, modules.map((m) => m.components)), sources: merged(all.sources, modules.map((m) => m.sources)) }
}

/** The components a person may put on a page. */
export const addable = (c: Catalogue): ComponentSpec[] => c.components.filter((x) => x.authored !== false && x.type !== 'Page')

/** Where this component's items can come from on a page of this kind. */
export function sourcesFor(component: ComponentSpec | undefined, sources: SourceSpec[], kind: string): SourceSpec[] {
  if (component?.data === 'none') return []
  return sources.filter((s) => (!s.pageKinds?.length || s.pageKinds.includes(kind)) && (!component?.accepts?.length || component.accepts.includes(s.type)))
}

export const presetsFor = (presets: Preset[], kind: string): Preset[] => presets.filter((p) => !p.pageKinds?.length || p.pageKinds.includes(kind))

const idsIn = (list: Entry[]): string[] => list.flatMap((e) => [e.id, ...(Array.isArray(e.children) ? idsIn(e.children as Entry[]) : [])])

/** A name no section of the page has yet. */
export function newId(doc: Doc, stem: string): string {
  const taken = new Set(idsIn(entriesOf(doc, '')))
  const base = stem.toLowerCase().replace(/[^a-z0-9-]+/g, '-').replace(/^-+|-+$/g, '') || 'section'
  let id = base
  for (let n = 2; taken.has(id); n++) id = `${base}-${n}`
  return id
}

/** The page with this section in place of the one of its name, or at its end. */
export function withSection(doc: Doc, section: Entry): Doc {
  return { ...doc, sections: placed(entriesOf(doc, ''), section) }
}
const placed = (list: Entry[], one: Entry) => (list.some((e) => e.id === one.id) ? list.map((e) => (e.id === one.id ? one : e)) : [...list, one])

/** The menu with this entry in place of the one of its name, or at its end. */
export const withItem = (doc: Doc, item: Entry): Doc => ({ ...doc, items: placed(entriesOf(doc, 'menu'), item) })

/** A place in the app: one / at the start, never another server. */
export const appPlace = (v: string) => /^\/(?![/\\])[^\s\\]*$/.test(v)

const DEVICES = ['phone', 'tablet', 'desktop', 'tv']
/** Where an entry sits on every kind of device: a placement, '' for the usual, or null where they differ. */
export function placementOf(item: Entry): string | null {
  const p = (item.placement ?? {}) as Record<string, string>
  if (!Object.keys(p).length) return ''
  return DEVICES.every((d) => p[d] === p.phone) && p.phone && Object.values(p).every((v) => v === p.phone) ? p.phone : null
}
export function placedAs(item: Entry, where: string): Entry {
  const next: Entry = { ...item }
  if (where) next.placement = Object.fromEntries(DEVICES.map((d) => [d, where]))
  else delete next.placement
  return next
}

/** These values with one set; nothing (undefined or empty) takes it out, so the built-in way applies. */
export function setValue(values: Record<string, unknown>, name: string, value: unknown): Record<string, unknown> {
  const next = { ...values }
  if (value === undefined || value === '' || (Array.isArray(value) && !value.length)) delete next[name]
  else next[name] = value
  return next
}

const WORDS = new Set(['string', 'text', 'markdown', 'url', 'route', 'icon', 'ref', 'time'])
/** Whether this editor can change a value of this kind without losing what is there. */
export function editable(spec: PropSpec, value: unknown): boolean {
  if (WORDS.has(spec.type)) return value === undefined || typeof value === 'string'
  return ['bool', 'int', 'number', 'enum', 'enumList', 'stringList', 'library', 'section'].includes(spec.type)
}
