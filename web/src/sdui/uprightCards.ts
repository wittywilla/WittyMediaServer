// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Posters keep their own shape in every look. Stage and Big picture ask for every row as wide cards, which put a title's
// upright poster in a wide box or cut it to a strip. There, a row of nothing but titles that have a poster, or of nothing
// but music, is drawn as it is in the other looks. What was being watched, episodes and photos keep their wide pictures.
// A television keeps what the page sent, and so does every other look, where a wide row is somebody's choice.
import { createContext } from 'react'
import type { Document, Layout, Node, NodeOf } from './screens'

/** The look the app is in (its menu's shell says it), '' before that is known. */
export const LookContext = createContext('')

const WIDE_LOOKS = ['stage', 'bigpicture']
const STYLE_OF: Record<string, 'poster' | 'album'> = { movie: 'poster', show: 'poster', season: 'poster', disc: 'poster', book: 'poster', comic: 'poster', album: 'album', artist: 'album', track: 'album' }
const WIDE = ['landscape', 'tile']

type Card = NodeOf<'Card'>
// By the card as it was sent: the same card in, the same card out, so the drawn ones are left alone when more come.
const kept = new WeakMap<Node, Node>()

function upright(card: Card, style: 'poster' | 'album'): Node {
  const had = kept.get(card)
  if (had) return had
  const p = card.props || {}
  const [width, height, aspect] = style === 'poster' ? [480, 720, '2/3'] as const : [480, 480, '1/1'] as const
  // The title's poster in place of its backdrop, at the same address but for its name.
  const image = p.image && { ...p.image, url: p.image.url.replace(/(\/pictures\/[^/?]+)-backdrop\b/, '$1-poster').replace(/([?&]w=)\d+/, `$1${width}`), kind: 'poster', width, height, aspect }
  const out = { ...card, props: { ...p, style, shape: style === 'poster' ? 'poster' : 'square', image } } as Node
  kept.set(card, out)
  return out
}

function walk(n: Node, l: Layout): Node {
  if (!n.children?.length) return n
  if (n.type === 'Shelf' || n.type === 'Grid') {
    const p = n.props || {}
    const cards = n.children
    const style = STYLE_OF[(cards[0] as Card).props?.kind || '']
    const size = style && l.cards?.[style]?.width?.[p.cardSize || 'm']
    if (!size || !WIDE.includes(p.cardStyle || '') || !cards.every((c) => c.type === 'Card' && STYLE_OF[c.props?.kind || ''] === style)) return n
    const card = style === 'poster' ? { width: size, height: Math.round(size * 1.5), shape: 'poster', aspect: '2/3' } : { width: size, height: size, shape: 'square', aspect: '1/1' }
    return { ...n, props: { ...p, cardStyle: style, card }, children: cards.map((c) => upright(c as Card, style)) } as Node
  }
  const kids = n.children.map((c) => walk(c, l))
  return kids.some((k, i) => k !== n.children![i]) ? { ...n, children: kids } as Node : n
}

/** The page as the look draws it, its rows of titles as posters. The same document where nothing changes. */
export function uprightCards(doc: Document, look: string): Document {
  const l = doc.layout
  if (!l || l.formFactor === 'tv' || !WIDE_LOOKS.includes(look)) return doc
  const root = walk(doc.root, l)
  return root === doc.root ? doc : { ...doc, root }
}
