// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What a music library's front page makes of the rows the server sends, so that nothing stands on it twice: which
// artists and albums a row shows, and which picture a mix or a music video is drawn with.
import type { Node } from './screens'

/** The rows of music videos on a front page. */
export const VIDEO_ROWS = ['latest-videos', 'new-music-videos']

type Props = { itemId?: string; title?: string }
type CardLike = { node: { props?: object } }
const props = (c: CardLike | Node) => (('node' in c ? c.node.props : c.props) || {}) as Props

// The names a various-artists credit goes by, and what stands between the artists of a joint one.
const VARIOUS = new Set(['va', 'v.a.', 'v/a', 'various', 'various artists'])
const BETWEEN = /, | & |; | \/ | feat\. | ft\. /i

/** Each artist once: no "various artists", and no joint credit of someone who has a card of their own here. */
export function eachArtistOnce<C extends CardLike>(cards: C[]): C[] {
  const names = new Set(cards.map((c) => (props(c).title || '').trim().toLowerCase()))
  return cards.filter((c) => {
    const name = (props(c).title || '').trim().toLowerCase()
    const parts = name.split(BETWEEN).map((n) => n.trim())
    return !VARIOUS.has(name) && !(parts.length > 1 && parts.some((n) => names.has(n)))
  })
}

// The newest albums counted as standing above: what every screen has of that row from the start, so the row below is the
// same on all of them and holds still when more of the newest come. And the fewest a row is worth showing with.
const ABOVE = 12
const FEWEST = 4

function sectionOf(n: Node, id: string): Node | undefined {
  if (n.id === id) return n
  for (const child of n.children || []) { const found = sectionOf(child, id); if (found) return found }
}

/** Albums to come back to, without those the rows above show already; where too few are left, those come last instead. */
export function notAbove<C extends CardLike>(cards: C[], root: Node): C[] {
  const ids = (section: string) => (sectionOf(root, section)?.children || []).map((n) => props(n).itemId || '')
  const above = new Set([...ids('quick'), ...ids('newest').slice(0, ABOVE)])
  const shown = (c: C) => above.has(props(c).itemId || '')
  const fresh = cards.filter((c) => !shown(c))
  return fresh.length >= FEWEST ? fresh : [...fresh, ...cards.filter(shown)]
}

/** What makes two pictures the same one: the content's mark in the address, else the address. */
export const pictureMark = (url: string) => /\/pictures\/[^/?]+\.([0-9a-f]+)(\?|$)/.exec(url)?.[1] ?? url

/** A title's wide still, at the same address as its poster; '' where the address is not a poster's. */
export function stillOf(url: string): string {
  const out = url.replace(/(\/pictures\/[^/?]+)-poster(\.[0-9a-f]+)?(?=\?|$)/, '$1-thumbnail')
  return out === url ? '' : out
}
