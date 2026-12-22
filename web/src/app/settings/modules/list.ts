// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import type { ManagedModule, Module, ModuleStore, ModuleWarning, StoreModule, StoreOverview, StoreVersion } from '../../api/client.generated'

// What the module pages show, worked out from the server's answers. Nothing here draws or asks, so node tests load it.

/** A module: what is installed, how the manager looks after it, and what each store in use offers. */
export type Item = {
  id: string
  name: string
  summary: string
  categories: string[]
  here?: Module
  managed?: ManagedModule
  offers: StoreModule[]
}

const byName = (a: { name: string }, b: { name: string }) => a.name.localeCompare(b.name)

/** Every module that is installed or offered, by name. The project's own store speaks first about one that several offer. */
export function items(installed: Module[], store: StoreOverview): Item[] {
  const official = new Set(store.stores.filter((s) => s.official).map((s) => s.id))
  const all = new Map<string, Item>()
  for (const m of installed) all.set(m.id, { id: m.id, name: m.name, summary: m.summary, categories: [], here: m, managed: store.installed.find((x) => x.id === m.id), offers: [] })
  for (const o of [...store.modules].sort((a, b) => Number(official.has(b.store)) - Number(official.has(a.store)))) {
    const known = all.get(o.id)
    if (!known) all.set(o.id, { id: o.id, name: o.name, summary: o.summary, categories: o.categories, offers: [o] })
    else {
      known.offers.push(o)
      if (!known.categories.length) known.categories = o.categories
    }
  }
  return [...all.values()].sort(byName)
}

/** The offer that updates come from: the store it was installed from, else the first by the same maker, else the first. */
export const mainOffer = (item: Item): StoreModule | undefined =>
  item.offers.find((o) => o.store === item.managed?.store) ?? item.offers.find((o) => !o.otherMaker) ?? item.offers[0]

/** The release channels, in the order they are always shown. */
export const CHANNELS = ['nightly', 'testing', 'alpha', 'beta', 'stable'] as const
export type ChannelName = (typeof CHANNELS)[number]

/** Whose builds a channel offers: nightly and testing only their own, the others their own and steadier ones. */
export const offeredBy = (channel: ChannelName): ChannelName[] =>
  channel === 'nightly' || channel === 'testing' ? [channel] : CHANNELS.slice(CHANNELS.indexOf(channel))

/** A version may say its channel and how people read it; a store that says neither offers it on every channel. */
// The server may name a channel this app doesn't know yet; such a version belongs to no channel here.
export type Versioned = StoreVersion

export const shownAs = (v: Versioned) => v.shown || v.version

/** The newest version on the channel that needs nothing accepted, else the newest there that can be had at all. */
export function pick(offer: StoreModule | undefined, channel?: ChannelName): Versioned | undefined {
  const on = channel && offeredBy(channel)
  const there = (offer?.versions as Versioned[] | undefined)?.filter((v) => !on || !v.channel || (on as string[]).includes(v.channel))
  return there?.find((v) => !v.refused && !v.warnings.length) ?? there?.find((v) => !v.refused)
}

/** What installing a module again takes: the version it has, else the newest, from its own store or one with the same maker's. */
export function again(item: Item, channel?: ChannelName): { offer: StoreModule; version: Versioned } | undefined {
  const same = item.offers.filter((o) => !o.otherMaker)
  const offer = same.find((o) => o.store === item.managed?.store) ?? same[0]
  const version = offer?.versions.find((v) => v.version === item.here?.version && !v.refused) ?? pick(offer, channel)
  return offer && version && { offer, version }
}

export const hasUpdate = (item: Item) => !!item.managed && (!!item.managed.pending || (!!item.managed.latest && !item.managed.pinned))

export type Shown = 'all' | 'installed' | 'new'
export type Filter = { find: string; shown: Shown; category: string; store: string }
export const NO_FILTER: Filter = { find: '', shown: 'all', category: '', store: '' }

export function matching(all: Item[], f: Filter): Item[] {
  const words = f.find.trim().toLowerCase().split(/\s+/).filter(Boolean)
  return all.filter((i) => {
    const text = [i.name, i.summary, i.id, ...i.categories].join(' ').toLowerCase()
    return words.every((w) => text.includes(w))
      && (f.shown === 'all' || (f.shown === 'installed') === !!i.here)
      && (!f.category || i.categories.includes(f.category))
      && (!f.store || i.offers.some((o) => o.store === f.store))
  })
}

export const categoriesOf = (all: Item[]) => [...new Set(all.flatMap((i) => i.categories))].sort((a, b) => a.localeCompare(b))

export const storeName = (stores: ModuleStore[], id: string | undefined) => stores.find((s) => s.id === id)?.name

/** The risks to accept, as the server takes them. */
export const risks = (warnings: ModuleWarning[]) => [...new Set(warnings.map((w) => w.risk))]

export type Line = { kind: 'head' | 'item' | 'text'; text: string }

/** A version's notes, for showing as plain lines: headings, points and paragraphs, with the marks of Markdown taken off. */
export function notes(markdown: string | undefined): Line[] {
  const plain = (s: string) => s.replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1').replace(/(\*\*|__|`)/g, '').trim()
  const lines: Line[] = []
  let open = false
  for (const raw of (markdown ?? '').split(/\r?\n/)) {
    const line = raw.trim()
    if (!line) { open = false; continue }
    const head = /^#{1,6}\s+(.*)$/.exec(line), item = /^[-*+]\s+(.*)$/.exec(line)
    if (head) { lines.push({ kind: 'head', text: plain(head[1]) }); open = false }
    else if (item) { lines.push({ kind: 'item', text: plain(item[1]) }); open = true }
    // A line that goes on belongs to the one before it.
    else if (open) lines[lines.length - 1].text += ' ' + plain(line)
    else { lines.push({ kind: 'text', text: plain(line) }); open = true }
  }
  return lines.filter((l) => l.text)
}
