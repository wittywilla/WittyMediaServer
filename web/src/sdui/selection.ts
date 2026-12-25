// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Which titles of a library grid are chosen. Kept by the title's number, apart from the page, so it lasts while more of
// the grid is read, while cards far away are left off the page, and while the grid is read again.

export type Picked = { id: string; show: boolean; title: string }

type Card = { type: string; props?: object; children?: Card[] }

// The drawn cards of these titles taken off the page ('gone'), or shown watched or not, at once: a page read again
// keeps what was scrolled to as it was.
export function cardsChanged<N extends Card>(node: N, ids: Set<string>, how: 'gone' | boolean): N {
  if (!node.children) return node
  const children = node.children.flatMap((c) => {
    const one = c.type === 'Card' ? pickedOf(c.props) : null
    if (!one || !ids.has(one.id)) return [cardsChanged(c, ids, how)]
    return how === 'gone' ? [] : [{ ...c, props: { ...c.props, watched: how, progress: undefined, ...(how ? { unwatched: undefined } : {}) } }]
  })
  return { ...node, children }
}

// A title's card names it: a film's or video's number, or show-7.
export function pickedOf(props: { itemId?: string; kind?: string; title?: string } | undefined): Picked | null {
  const m = /^(show-)?(\d+)$/.exec(props?.itemId ?? '')
  if (!props || !m) return null
  const show = !!m[1] || props.kind === 'show'
  return show || ['movie', 'video', 'disc', 'episode'].includes(props.kind ?? '') ? { id: m[2], show, title: props.title ?? '' } : null
}

export class Selection {
  chosen = new Map<string, Picked>()
  /** Chosen on purpose with nothing chosen yet, so that a press chooses. */
  private started = false
  /** The titles the grid has read, in its order, and how many it says there are. */
  order: Picked[] = []
  total = 0
  // Where a range starts, and what was chosen beside it.
  private anchor = ''
  private base = new Map<string, Picked>()
  private listeners = new Set<() => void>()

  get size() { return this.chosen.size }
  get active() { return this.started || this.chosen.size > 0 }
  subscribe = (tell: () => void) => { this.listeners.add(tell); return () => { this.listeners.delete(tell) } }
  /** 0: nothing is being chosen. 1: not chosen. 2: chosen. */
  state = (id: string): 0 | 1 | 2 => (this.chosen.has(id) ? 2 : this.active ? 1 : 0)
  private told() { for (const tell of this.listeners) tell() }

  private version = 0
  snapshot = () => this.version
  private changed() { this.version++; this.told() }

  show(order: Picked[], total: number) {
    this.order = order
    this.total = Math.max(total, order.length)
    this.changed()
  }
  start() { this.started = true; this.changed() }
  toggle(one: Picked) {
    if (!this.chosen.delete(one.id)) this.chosen.set(one.id, one)
    this.anchor = one.id
    this.base = new Map(this.chosen)
    this.changed()
  }
  /** Everything from the last one pressed to this one, in place of the last such run. */
  range(to: Picked) {
    const at = (id: string) => this.order.findIndex((x) => x.id === id)
    const a = at(this.anchor), b = at(to.id)
    if (a < 0 || b < 0) { this.toggle(to); return }
    this.chosen = new Map(this.base)
    for (const x of this.order.slice(Math.min(a, b), Math.max(a, b) + 1)) this.chosen.set(x.id, x)
    this.changed()
  }
  /** Where a range is to start, when nothing was pressed yet. */
  from(one: Picked) { if (!this.order.some((x) => x.id === this.anchor) || !this.chosen.size) { this.anchor = one.id; this.base = new Map(this.chosen) } }
  set(all: Iterable<Picked>) {
    this.chosen = new Map(Array.from(all, (x) => [x.id, x]))
    this.base = new Map(this.chosen)
    this.started = true
    this.changed()
  }
  drop(ids: Iterable<string>) {
    for (const id of ids) { this.chosen.delete(id); this.base.delete(id) }
    this.changed()
  }
  stop() {
    this.started = false
    this.chosen = new Map()
    this.base = new Map()
    this.anchor = ''
    this.changed()
  }
}
