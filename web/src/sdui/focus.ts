// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Where a remote, a game pad or the arrow keys go next on a server-driven page
// (docs/SDUI.md, "Focus"). The page's order decides, never geometry: left and right move
// inside a row and stop at its ends, a grid moves by row and column, and up and down go
// to the previous or next stop in the page's order, landing where that group was left.
// Plain data in, an ID out, so the rule is tested here and the page only carries it out.

import type { Node } from './screens.ts'

export type Dir = 'up' | 'down' | 'left' | 'right'

// A stop is what up and down move between: a row, a grid, a strip of tabs, or one thing
// that stands alone (a spotlight, a title's header, a banner).
// A schedule (TimeGrid) is one too: `times` says each member's row and when it starts and ends, since up and down keep to
// the same time there.
// A list a look draws in CSS columns (Compact's lists read down each column, then across) says so with `starts`: the
// index of each column's first member, as drawn now. Up and down then stay in a column, left and right go across.
export type Stop = { id: string; kind: 'row' | 'grid' | 'single' | 'time'; members: string[]; columns: number; times?: { row: string; start: number; end: number }[]; from?: number; starts?: number[] }

export type FocusMap = { stops: Stop[]; stopOf: Record<string, number>; start: string }

const SIDEWAYS = new Set(['Shelf', 'Tabs'])

// columnsDrawn: where each column of a list starts, when the page draws that list in CSS columns (its style sheet's
// `columns`, which the document knows nothing of): read from the page itself, since the count follows the window's
// width. undefined: one column, or not drawn (a test, a page not on screen).
export function columnsDrawn(members: string[]): number[] | undefined {
  if (typeof document === 'undefined' || typeof CSS === 'undefined' || members.length < 2) return undefined
  const at = (id: string) => document.querySelector<HTMLElement>(`[data-sdui-focus="${CSS.escape(id)}"]`)
  const first = at(members[0])
  let box: HTMLElement | null = first?.parentElement ?? null
  for (let up = 0; box && up < 4; up++, box = box.parentElement) {
    const style = getComputedStyle(box)
    if (style.columnCount !== 'auto' || style.columnWidth !== 'auto') break
  }
  if (!first || !box || box.matches('.sdui, body')) return undefined
  const style = getComputedStyle(box)
  if (style.columnCount === 'auto' && style.columnWidth === 'auto') return undefined
  const starts = [0]
  let edge = first.getBoundingClientRect().left
  members.forEach((id, k) => {
    const x = k ? at(id)?.getBoundingClientRect().left : undefined
    if (x !== undefined && Math.abs(x - edge) > 1) { starts.push(k); edge = x }
  })
  return starts.length > 1 ? starts : undefined
}

// focusMap: the page's stops in order. `columns` says how many columns a grid is drawn
// with now, which the page knows and the document only suggests.
// `lines` says, for a Credits section, which of its parts share a line as drawn (creditLines); without it each part
// is a line of its own.
// `flows` says where the columns of a list drawn in CSS columns start (columnsDrawn reads the page).
export function focusMap(root: Node, columns: (gridId: string, sent: number) => number = (_id, sent) => sent, lines: (sectionId: string) => string[][] | undefined = () => undefined, flows: (members: string[]) => number[] | undefined = columnsDrawn): FocusMap {
  // Document order is reading order, and is what `focus.order` numbers; cards that arrived
  // later joined their group at the end, where the document has them.
  const focusable: { node: Node }[] = []
  const walk = (x: Node) => {
    if (x.focus) focusable.push({ node: x })
    for (const c of x.children || []) walk(c)
  }
  walk(root)
  const holders = new Map<string, Node>()
  const rowOf = new Map<string, string>()
  const find = (x: Node) => { holders.set(x.id, x); x.children?.forEach((c) => { if (x.type === 'TimeRow') rowOf.set(c.id, x.id); find(c) }) }
  find(root)
  const stops: Stop[] = []
  const stopOf: Record<string, number> = {}
  const byGroup = new Map<string, number>()
  let start = ''
  for (const { node } of focusable) {
    const f = node.focus!
    if (f.default) start = node.id
    if (!f.group) {
      stopOf[node.id] = stops.length
      stops.push({ id: node.id, kind: 'single', members: [node.id], columns: 1 })
      continue
    }
    const holder = holders.get(f.group)
    // Cast and crew are one group in the document, drawn as lines of parts (the cast, the guest stars, each
    // department): each line is a stop of its own, so left and right move along it, across the parts that share it,
    // and up and down between lines (docs/SDUI.md, Credits). A line is named for its first part.
    const part = holder?.type === 'Credits' && node.type === 'Card' ? node.props?.group || '' : ''
    const line = part ? lines(f.group)?.find((l) => l.includes(part)) : undefined
    const key = part ? f.group + '/' + (line ? line[0] : part) : f.group
    let at = byGroup.get(key)
    if (at === undefined) {
      // A show's episodes are a grid of cards, or a playlist of one column (render/components.tsx).
      const grid = holder?.type === 'Grid' || holder?.type === 'List' || holder?.type === 'TrackList' || holder?.type === 'SeasonList'
      const sent = holder?.type === 'Grid' ? holder.props?.columns || 1 : 1
      const cols = holder?.type === 'Grid' || holder?.type === 'SeasonList' ? Math.max(1, columns(f.group, sent)) : 1
      at = stops.length
      byGroup.set(key, at)
      if (holder?.type === 'TimeGrid') stops.push({ id: key, kind: 'time', members: [], columns: 1, times: [], from: holder.props?.start || 0 })
      else stops.push({ id: key, kind: grid ? 'grid' : holder && !SIDEWAYS.has(holder.type) && holder.type !== 'Stack' ? 'row' : 'row', members: [], columns: cols })
    }
    stopOf[node.id] = at
    stops[at].members.push(node.id)
    if (node.type === 'TimeSlot') stops[at].times?.push({ row: rowOf.get(node.id) || '', start: node.props?.start || 0, end: node.props?.end || 0 })
  }
  for (const s of stops) {
    if (s.kind !== 'grid' || s.columns !== 1 || holders.get(s.id)?.type !== 'List') continue
    const starts = flows(s.members)
    if (starts && starts.length > 1) s.starts = starts
  }
  return { stops, stopOf, start: start || focusable[0]?.node.id || '' }
}

// timeAt: the time up and down keep to in a schedule: the one kept since they were first pressed, while the slot focus is
// on still holds it, else where that slot starts in view.
export function timeAt(stop: Stop, from: string, left: Record<string, string>): number {
  const at = stop.times?.[stop.members.indexOf(from)]
  if (!at) return 0
  const kept = Number(left[stop.id + '@'])
  return kept >= at.start && kept < at.end ? kept : Math.max(at.start, stop.from || 0)
}

// next: where focus goes from `from`. `left` is each group's remembered member. null:
// nowhere that way on this page, so whatever is around the page may take the key.
export function next(map: FocusMap, from: string, dir: Dir, left: Record<string, string> = {}): string | null {
  const at = map.stopOf[from]
  if (at === undefined) return map.start || null
  const stop = map.stops[at]
  const i = stop.members.indexOf(from)
  const enter = (to: number): string | null => {
    const s = map.stops[to]
    if (!s) return null
    const was = left[s.id]
    return was && s.members.includes(was) ? was : s.members[0]
  }
  if (stop.kind === 'time' && stop.times) {
    const times = stop.times
    if (dir === 'left' || dir === 'right') { const to = i + (dir === 'right' ? 1 : -1); return times[to]?.row === times[i].row ? stop.members[to] : null }
    const rows = [...new Set(times.map((x) => x.row))]
    const row = rows[rows.indexOf(times[i].row) + (dir === 'down' ? 1 : -1)]
    if (row === undefined) return enter(dir === 'up' ? at - 1 : at + 1)
    const when = timeAt(stop, from, left)
    // The slot on at that time in the next row, else the nearest one to it.
    let best = -1, far = Infinity
    times.forEach((x, k) => { if (x.row !== row) return; const d = when < x.start ? x.start - when : when >= x.end ? when - x.end + 1 : 0; if (d < far) { far = d; best = k } })
    return stop.members[best] ?? null
  }
  if (stop.kind === 'grid' && stop.starts) {
    // Drawn in columns that read downwards: up and down keep to the column and leave the list at its ends; left and
    // right go to the same line of the next column, or that column's last line where it is shorter.
    const starts = stop.starts, n = stop.members.length
    let c = starts.length - 1
    while (c > 0 && starts[c] > i) c--
    const end = (k: number) => (starts[k + 1] ?? n) - 1
    const line = i - starts[c]
    if (dir === 'up') return line > 0 ? stop.members[i - 1] : enter(at - 1)
    if (dir === 'down') return i < end(c) ? stop.members[i + 1] : enter(at + 1)
    const to = c + (dir === 'right' ? 1 : -1)
    return to >= 0 && to < starts.length ? stop.members[Math.min(starts[to] + line, end(to))] : null
  }
  if (stop.kind === 'grid') {
    const cols = stop.columns
    if (dir === 'left') return i % cols > 0 ? stop.members[i - 1] : null
    if (dir === 'right') return i % cols < cols - 1 && i + 1 < stop.members.length ? stop.members[i + 1] : null
    if (dir === 'up') return i - cols >= 0 ? stop.members[i - cols] : enter(at - 1)
    // Down from the row above a short last row lands on that row's last card.
    if (i + cols < stop.members.length) return stop.members[i + cols]
    const lastRow = Math.floor((stop.members.length - 1) / cols)
    if (Math.floor(i / cols) < lastRow) return stop.members[stop.members.length - 1]
    return enter(at + 1)
  }
  if (dir === 'left') return i > 0 ? stop.members[i - 1] : null
  if (dir === 'right') return i < stop.members.length - 1 ? stop.members[i + 1] : null
  return enter(dir === 'up' ? at - 1 : at + 1)
}
