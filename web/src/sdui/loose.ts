// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What stands on a server-driven page and isn't in the document's own order: a card the app draws in a section's place
// ("Can't decide?"), a title's genres, a button at the foot of home. Up and down stop at these too, a line at a time,
// where the page has them; without this a remote or a controller passed them by.

export type Dir = 'up' | 'down' | 'left' | 'right'

const PRESSABLE = 'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), summary, [tabindex="0"]'
const OWN = '[data-sdui-focus], [data-sdui-stop], [data-sdui-head], [data-sdui-keys], [data-nav-skip], [role=grid], [role=dialog], [role=menu], [aria-hidden="true"], [inert], .ff-tv.kind-detail:has(> .sdui-seasons) > .sdui-table[data-look="facts"]'

/** Whether this control is outside the document's order. One beside a card or in a row's line belongs to that line. */
export function isLoose(el: HTMLElement): boolean {
  if (el.closest(OWN)) return false
  const line = el.closest('li, tr, [role=row], .sdui-item')
  return !line?.querySelector('[data-sdui-focus]')
}

const drawn = (el: HTMLElement) => {
  if (el.tabIndex < 0 || !el.getClientRects().length || (el.closest('details:not([open])') && !el.closest('summary'))) return false
  const s = getComputedStyle(el)
  return s.visibility !== 'hidden' && s.pointerEvents !== 'none'
}
const after = (a: Node, b: Node) => !!(a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING)

/** The controls on the line `el` stands on, among `all`: the same height on the page, near enough. */
function lineOf(el: HTMLElement, all: HTMLElement[]): HTMLElement[] {
  const r = el.getBoundingClientRect(), middle = r.top + r.height / 2
  return all.filter((x) => { const b = x.getBoundingClientRect(); return b.top < middle && b.bottom > middle })
}

/** The line entered: on what is chosen in it, else on its first control. */
const entry = (line: HTMLElement[]) => line.find((x) => x.matches('[aria-current=true], [aria-selected=true], [aria-checked=true]')) || line[0]

/**
 * Where up or down goes from `cur` when something loose lies before `goal`, the place the document's order says (null:
 * nowhere on this page). Null when nothing does.
 */
export function looseStop(page: HTMLElement, cur: HTMLElement, goal: HTMLElement | null, dir: Dir): HTMLElement | null {
  if (dir !== 'up' && dir !== 'down') return null
  const all = Array.from(page.querySelectorAll<HTMLElement>(PRESSABLE)).filter((el) => isLoose(el) && drawn(el))
  if (!all.length) return null
  const mine = isLoose(cur) ? lineOf(cur, all) : []
  const between = all.filter((el) => el !== cur && !mine.includes(el) && (dir === 'down'
    ? after(cur, el) && (!goal || after(el, goal))
    : after(el, cur) && (!goal || after(goal, el))))
  const first = dir === 'down' ? between[0] : between[between.length - 1]
  return first ? entry(lineOf(first, between)) : null
}

/** From a loose control, the document's own next stop that way: the ID of the nearest one after (or before) it. */
export function stopBeside(page: HTMLElement, cur: HTMLElement, dir: Dir): string | null {
  const stops = Array.from(page.querySelectorAll<HTMLElement>('[data-sdui-focus]')).filter((el) => el.getClientRects().length > 0 && (dir === 'down' ? after(cur, el) : after(el, cur)))
  return (dir === 'down' ? stops[0] : stops[stops.length - 1])?.getAttribute('data-sdui-focus') ?? null
}

/** Within one part of a page: the control entered by going up or down a line, or null at its first or last line. */
export function nextLine(cur: HTMLElement, all: HTMLElement[], dir: Dir): HTMLElement | null {
  if (cur.matches('[data-sdui-slide]')) return null
  const r = cur.getBoundingClientRect()
  const way = all.filter((x) => { const b = x.getBoundingClientRect(); return dir === 'down' ? b.top >= r.bottom - 2 : b.bottom <= r.top + 2 })
  const at = (x: HTMLElement) => x.getBoundingClientRect().top
  const first = way.sort((a, b) => (dir === 'down' ? at(a) - at(b) : at(b) - at(a)))[0]
  return first ? entry(lineOf(first, all.filter((x) => way.includes(x)))) : null
}

/** What the page drew in the place of a part that is put away: the first control of the same section. */
export function standIn(hidden: HTMLElement): HTMLElement | null {
  const all = Array.from(hidden.closest('[data-sdui-section]')?.querySelectorAll<HTMLElement>(PRESSABLE) ?? []).filter((el) => isLoose(el) && drawn(el))
  return all[0] ? entry(lineOf(all[0], all)) : null
}
