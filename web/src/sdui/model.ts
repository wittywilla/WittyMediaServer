// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The renderer's pure layout step: a document from the server becomes a tree of views, each saying what is drawn
// (which text parts, how many lines, how big the cards are, how many placeholders) and what assistive technology is
// told. The React components in render/ draw the views. That the page then comes out as SDUI 9 says is checked in a
// real browser, from the page itself (web/tests/screens), not from these views.

import { CARD_STYLES } from './cardStyles.ts'
import type { SectionItems } from './answers.ts'
import type { ActionButton, CardProps, ComponentType, CreditGroup, CreditsProps, Document, Fact, FilterField, Layout, More, Node, NodeOf, SortChoice, TimeSlotProps } from './screens.ts'
import { t, tn, tx } from './words.ts'

type Drawn = {
  id: string
  depth: number
  label: string
  state?: string
  scope?: string
  text: Record<string, string>
  lines: Record<string, number>
  placeholders?: number
  cardStyle?: string
  cardWidth?: number
  cardHeight?: number
  hasMore?: boolean
  peek?: number
  shows?: string[]
  progress?: number
  children: View[]
}
export type ViewOf<T extends ComponentType> = T extends ComponentType ? Drawn & { type: T; node: NodeOf<T> } : never
export type View = ViewOf<ComponentType>

export type PageModel = { title: string; root: View; layout: Layout }

const join = (...parts: (string | undefined)[]) => parts.filter(Boolean).join(', ')

// A document that doesn't say its profile is for the web: what `witty-screens` falls back to, as far as it is drawn.
export const WEB_LAYOUT: Layout = {
  formFactor: 'web', scale: 2, breakpoint: 'large', safeArea: { top: 0, right: 0, bottom: 0, left: 0 }, focusEngine: false, density: 'comfortable',
  spacing: { none: 0, xs: 4, s: 8, m: 16, l: 24, xl: 48 },
  text: { display: 28, pageTitle: 28, heading: 20, title: 16, body: 14, caption: 12, badge: 11 },
  cards: {}, hero: { width: 1600, height: 620 }, peek: 0, dock: { placement: 'bottom', height: 64, hintSize: 12 },
  imageWidths: [120, 160, 240, 320, 480, 640, 960, 1280, 1920, 2560, 3840],
  budget: { maxSections: 40, eagerSections: 8, shelfItems: 20, gridItems: 60, listItems: 50, pageSize: 48, heroItems: 6, repeats: 16 },
  textLimits: { title: 120, subtitle: 120, synopsis: 220, overview: 900 }, externalLinks: true,
}

// contentWidth: the width sections have to themselves, in points.
export function contentWidth(l: Layout): number {
  const usual: Record<string, number> = { compact: 390, medium: 720, expanded: 1024, large: 1440 }
  const width = l.canvas?.width || usual[l.breakpoint] || 1440
  return width - 2 * sideMargin(l)
}

// sideMargin: what is kept free at each side: the safe area, or where there is none a step (l on a desk, m elsewhere).
export const sideMargin = (l: Layout): number => (l.safeArea.left + l.safeArea.right > 0 ? l.safeArea.left : (l.formFactor === 'desktop' || l.formFactor === 'web' ? l.spacing.l : l.spacing.m) || 0)

// cardGap: the distance between cards in a row or grid.
export const cardGap = (l: Layout): number => (l.breakpoint === 'compact' ? (l.spacing.s || 0) + (l.spacing.xs || 0) : l.spacing.m || 0)

export const sectionGap = (l: Layout): number => (l.breakpoint === 'compact' ? l.spacing.m : l.spacing.l) || 0

// placeholders: how many grey cards a loading row shows: those at least partly on
// screen, and no more than the row's first page.
export function placeholders(l: Layout, cardWidth: number): number {
  if (cardWidth <= 0) return 0
  const gap = cardGap(l)
  const n = Math.floor((contentWidth(l) + gap) / (cardWidth + gap)) + 1
  return Math.max(1, Math.min(n, Math.max(1, l.budget.shelfItems)))
}

// gridColumns: for a window that changed size without crossing a breakpoint. `content`
// is the width the grid really has.
export function gridColumns(l: Layout, cardWidth: number, content: number, sent?: number): number {
  if (l.focusEngine || l.formFactor === 'tv') return sent || 1
  if (cardWidth <= 0) return sent || 1
  const gap = cardGap(l)
  return Math.max(cardWidth < 130 ? 3 : 2, Math.floor((content + gap) / (cardWidth + gap)))
}

const percent = (progress: number | undefined): number | undefined => (progress === undefined ? undefined : Math.trunc(progress * 100 + 0.5))

// plainText: Markdown as assistive technology reads it: links by their text, marks
// removed, white space folded.
export function plainText(s: string): string {
  return s.replace(/\[([^\]]*)\]\([^)]*\)/g, '$1').replace(/[*_`#>]+/g, '').replace(/\s+/g, ' ').trim()
}

// The buttons a header, a slide or a row carries, named in the app's language.
export const buttonsOf = (actions: ActionButton[] | undefined): ActionButton[] => (actions || []).filter((b) => b.action?.type !== 'launch').map((b) => ({ ...b, label: tx(b.label) }))

/**
 * A page without what only starts an installed Android app (`launch`), which a browser can't: a Button or a row that did
 * only that goes, anything else loses the action. The same node comes back where nothing changes.
 */
export function withoutLaunch(node: Node): Node {
  const kids = node.children?.filter((c) => !((c.type === 'Button' || c.type === 'ListItem') && c.action?.type === 'launch')).map(withoutLaunch)
  const changed = !!kids && (kids.length !== node.children!.length || kids.some((k, i) => k !== node.children![i]))
  if (node.action?.type !== 'launch' && !changed) return node
  const out = { ...node, ...(changed ? { children: kids } : {}) } as Node
  if (out.action?.type === 'launch') delete out.action
  return out
}

export const factsOf = (facts: Fact[] | undefined): string[] => (facts || []).map((f) => f.value)

export const choiceOf = (f: FilterField | SortChoice): string => tx(f.options.find((o) => o.value === (f.value ?? ''))?.label)

// The first node of a type in the tree, typed as it is.
export function firstOf<T extends ComponentType>(root: Node, type: T): NodeOf<T> | undefined {
  if (root.type === type) return root as NodeOf<T>
  for (const c of root.children || []) { const hit = firstOf(c, type); if (hit) return hit }
  return undefined
}

// Where more of a section's items are. Any section the server pages carries it, also those (List, TrackList,
// NumberedRow) whose generated properties don't name it.
export const moreOf = (n: Node): More | undefined => (n.props as { more?: More } | undefined)?.more

export function spokenDuration(sec: number): string {
  const m = Math.trunc(sec / 60), s = sec % 60
  // The English says "1 minutes", as the golden cases do; the catalogues give each language its plural forms.
  const secs = () => tn('{count} seconds', '{count} seconds', s, { count: String(s) })
  const mins = () => tn('{count} minutes', '{count} minutes', m, { count: String(m) })
  if (m === 0) return secs()
  if (s === 0) return mins()
  return t('{minutes} {seconds}', { minutes: mins(), seconds: secs() })
}

export function clock(sec: number): string {
  const two = (n: number) => String(n).padStart(2, '0')
  if (sec >= 3600) return `${Math.trunc(sec / 3600)}:${two(Math.trunc(sec % 3600 / 60))}:${two(sec % 60)}`
  return `${Math.trunc(sec / 60)}:${two(sec % 60)}`
}

const styleOf = (p: CardProps) => CARD_STYLES[p.style || ''] ?? { shape: 'poster', shows: ['title', 'subtitle'], titleLines: 1, subtitleLines: 1 }

// cardLabel: a card's accessibility label: the parts its style shows, in the style's order.
export function cardLabel(p: CardProps): string {
  const parts: (string | undefined)[] = []
  if (p.rank !== undefined) parts.push(t('Number {number}', { number: String(p.rank) }))
  const { shows } = styleOf(p)
  if (!shows.includes('title')) parts.push(p.title) // a photo's name is read, though not drawn
  // A channel with no picture wears its number and name on its face: the spoken name starts with those words.
  const faced = p.kind === 'channel' && !p.image && !!p.number && !!p.title
  if (faced) parts.push(`${p.number} ${p.title}`)
  for (const s of shows) {
    if (faced && (s === 'title' || s === 'number')) continue
    switch (s) {
      case 'title': case 'subtitle': case 'remaining': parts.push(p[s]); break
      case 'number': if (p.number) parts.push(t('Channel {number}', { number: p.number })); break
      case 'now': if (p.now) parts.push(t('now {title}', { title: p.now.title })); break
      case 'next': if (p.next) parts.push(t('next {title}', { title: p.next.title })); break
      case 'progress': if (p.progress !== undefined && !p.now) parts.push(t('{percent} percent watched', { percent: String(percent(p.progress)) })); break
      case 'watched': if (p.watched) parts.push(t('Watched')); break
      case 'unwatched': if (p.unwatched !== undefined) parts.push(tn('{count} unwatched', '{count} unwatched', p.unwatched, { count: String(p.unwatched) })); break
      case 'count': if (p.count !== undefined) parts.push(tn('{count} item', '{count} items', p.count, { count: String(p.count) })); break
      case 'badges': parts.push(...(p.badges || []).map((b) => tx(b))); break
    }
  }
  return join(...parts)
}

function card(e: Drawn, p: CardProps, parent: Node | undefined) {
  const say = (part: string, v: string | undefined, lines = 0) => {
    if (!v) return
    e.text[part] = v
    if (lines > 0) e.lines[part] = lines
    e.shows!.push(part)
  }
  e.shows = []
  if (parent?.type === 'Hero') {
    // A slide of a Hero: a group, not a button; its buttons are drawn in it.
    e.label = join(p.title, factsOf(p.facts).join(', '))
    say('title', p.title, 2)
    say('synopsis', p.synopsis, 3)
    return
  }
  e.label = cardLabel(p)
  const style = styleOf(p)
  const titles = (parent?.props as { showTitles?: boolean } | undefined)?.showTitles !== false
  if (p.rank !== undefined) say('rank', String(p.rank))
  for (const s of style.shows) {
    switch (s) {
      case 'title': if (titles) say(s, p.title, style.titleLines); break
      case 'subtitle': if (titles) say(s, p.subtitle, style.subtitleLines); break
      case 'synopsis': say(s, p.synopsis, 2); break
      case 'remaining': case 'number': say(s, p[s]); break
      case 'now': case 'next': say(s, p[s]?.title, 1); break
      case 'unwatched': case 'count': say(s, p[s] === undefined ? '' : String(p[s])); break
      case 'badges': say(s, (p.badges || []).map((b) => tx(b)).join(' ')); break
      case 'progress': if (p.progress !== undefined) { e.progress = percent(p.progress); e.shows.push(s) } break
      case 'watched': if (p.watched) e.shows.push(s); break
    }
  }
}

// A card's view, kept by its node: when more of a grid's items arrive, the section is a new node
// but the cards already there are the same nodes (applyItems), so they get the same views back and
// the drawn cards (memo) are left alone. Without this, every card of a big grid drew again each
// time a page of it arrived: 298,565 component renders to scroll 1,500 films (#643). A card's view
// depends on its node, its depth, its section's type and showTitles, and (for anything inside it)
// the layout and the page's title; all are checked.
type KeptCard = { v: View; depth: number; ptype?: string; titles: boolean; l: Layout; title: string }
const keptCards = new WeakMap<Node, KeptCard>()

function viewOf(x: Node, depth: number, parent: Node | undefined, l: Layout, pageTitle: string): View {
  if (x.type !== 'Card') return makeView(x, depth, parent, l, pageTitle)
  const ptype = parent?.type, titles = (parent?.props as { showTitles?: boolean } | undefined)?.showTitles !== false
  const had = keptCards.get(x)
  if (had && had.depth === depth && had.ptype === ptype && had.titles === titles && had.l === l && had.title === pageTitle) return had.v
  const v = makeView(x, depth, parent, l, pageTitle)
  keptCards.set(x, { v, depth, ptype, titles, l, title: pageTitle })
  return v
}

function makeView(x: Node, depth: number, parent: Node | undefined, l: Layout, pageTitle: string): View {
  const e: Drawn = { id: x.id, depth, label: '', state: x.state || undefined, scope: x.scope || undefined, text: {}, lines: {}, children: [] }
  const say = (part: string, v: string | undefined, lines = 0) => { if (v) { e.text[part] = v; if (lines > 0) e.lines[part] = lines } }
  const size = (style: string | undefined, box: { width: number; height?: number } | undefined) => {
    if (box) { e.cardStyle = style || undefined; e.cardWidth = box.width; e.cardHeight = box.height || 0 }
  }
  e.hasMore = !!moreOf(x) && x.state !== 'deferred' && x.state !== 'error'
  // What a heading says, for every component that has one.
  const heading = (p: { title?: string; subtitle?: string; emptyText?: string }) => {
    say('title', tx(p.title), 1); say('subtitle', tx(p.subtitle)); say('empty', tx(p.emptyText))
  }
  switch (x.type) {
    case 'Page': e.label = tx(x.props?.title); break
    case 'Shelf': case 'Carousel': case 'Grid': {
      const p = x.props || {}
      heading(p)
      size(p.cardStyle, p.card)
      if (x.state === 'deferred') e.placeholders = placeholders(l, e.cardWidth || 0)
      if (x.type === 'Shelf' && x.props?.peek !== false) e.peek = l.peek
      // A row without a title has no name of its own; a grid takes its page's.
      e.label = tx(p.title) || (x.type === 'Grid' ? pageTitle : '')
      break
    }
    case 'List': case 'NumberedRow': heading(x.props || {}); delete e.lines.title; e.label = tx(x.props?.title) || pageTitle; break
    case 'Card': card(e, x.props || {}, parent); break
    case 'Hero':
      e.label = tx(x.props?.title) || t('Featured')
      size('', x.props?.size)
      if (x.props?.peek) e.peek = l.peek
      break
    case 'Dock': e.label = tx(x.props?.title) || t('Options'); break
    // Both are named for the page: a list of tabs, or a board of widgets, is never nameless.
    case 'Tabs': case 'CrossBar': case 'WidgetGrid': e.label = pageTitle; break
    case 'Widget': e.label = tx(x.props?.title); say('title', e.label); break
    case 'Tab': e.label = tx(x.props?.label); say('title', e.label, 1); break
    case 'FilterBar': e.label = t('Filter and sort'); say('count', tx(x.props?.countText)); break
    case 'DetailHeader': {
      const p = x.props || {}
      e.label = p.title || ''
      say('title', p.title, 2); say('tagline', p.tagline); say('overview', p.overview, 4)
      e.progress = percent(p.progress)
      break
    }
    case 'SeasonList': e.label = t('Episodes'); size('episode', x.props?.card); break
    case 'TrackList': e.label = t('Tracks'); break
    case 'Credits': e.label = tx(x.props?.title) || t('Cast and crew'); say('title', tx(x.props?.title), 1); size('person', x.props?.card); break
    case 'Track': {
      const p = x.props || {}
      const list = parent?.type === 'TrackList' ? parent.props || {} : {}
      const parts: (string | undefined)[] = []
      if (p.disc !== undefined && (list.discs || 0) > 1) parts.push(t('Disc {n}', { n: p.disc }))
      if (p.number !== undefined && list.showNumbers !== false) parts.push(t('Track {number}', { number: String(p.number) }))
      parts.push(p.title)
      say('title', p.title, 1)
      // The song's own artist when it isn't the album's (a guest), whatever showArtist says.
      const who = list.showArtist ? p.artist : p.credit
      parts.push(who); say('subtitle', who)
      if (p.durationSec !== undefined && list.showDuration !== false) { parts.push(spokenDuration(Math.trunc(p.durationSec))); say('duration', clock(Math.trunc(p.durationSec))) }
      e.label = join(...parts)
      e.progress = percent(p.progress)
      break
    }
    case 'Banner': {
      const p = x.props || {}
      e.label = join(tx(p.title), tx(p.text), tx(p.buttonLabel))
      say('title', tx(p.title), 2); say('text', tx(p.text), 2); say('button', tx(p.buttonLabel))
      break
    }
    case 'Text': {
      const p = x.props || {}
      const shown = tx(p.text)
      e.label = p.format === 'markdown' ? plainText(shown) : shown
      say('text', shown, p.maxLines)
      break
    }
    case 'Notice': {
      const p = x.props || {}
      e.label = [tx(p.title), tx(p.text)].filter(Boolean).join('. ')
      say('title', tx(p.title)); say('text', tx(p.text)); say('button', tx(p.buttonLabel))
      break
    }
    case 'Button': e.label = tx(x.props?.label); say('title', e.label, 1); break
    case 'Image': e.label = x.props?.alt || ''; break
    case 'SearchBox': e.label = t('Search'); say('placeholder', tx(x.props?.placeholder)); break
    case 'ListItem': {
      const p = x.props || {}
      e.label = join(tx(p.title), tx(p.subtitle), tx(p.trailing))
      say('title', tx(p.title), 1); say('subtitle', tx(p.subtitle), 1); say('trailing', tx(p.trailing))
      break
    }
    case 'NativeView': e.label = x.props?.view || ''; break
    case 'QR': e.label = t('QR code: {what}', { what: tx(x.props?.label) || x.props?.value || '' }); say('title', tx(x.props?.label)); break
    case 'Form': e.label = tx(x.props?.title) || pageTitle; say('title', tx(x.props?.title)); break
    case 'TimeGrid': e.label = tx(x.props?.title) || t('Schedule'); break
    case 'TimeRow': e.label = [x.props?.number, tx(x.props?.title)].filter(Boolean).join(' '); break
    case 'TimeSlot': {
      const p = x.props || {}
      e.label = slotLabel(p, p.progress !== undefined)
      say('title', p.title, 1); say('subtitle', p.subtitle); say('details', p.details)
      break
    }
    case 'Table': case 'LogView': heading(x.props || {}); e.label = tx(x.props?.title) || pageTitle; break
    case 'TableRow': {
      const p = x.props || {}
      const cells = p.cells || []
      e.label = join(tx(p.title), ...(cells[0] === p.title ? cells.slice(1) : cells))
      say('title', tx(p.title), 1)
      break
    }
    case 'LogLine': {
      const p = x.props || {}
      e.label = join(p.time, p.from, tx(p.text))
      say('time', p.time); say('from', p.from); say('text', tx(p.text))
      break
    }
    case 'Progress': {
      const p = x.props || {}
      e.label = join(tx(p.label), tx(p.phase), p.text)
      say('label', tx(p.label)); say('phase', tx(p.phase)); say('text', p.text)
      break
    }
    case 'Countdown': e.label = tx(x.props?.label); say('label', e.label); break
    case 'Code': {
      const p = x.props || {}
      // A covered code is never part of what is read out.
      e.label = join(tx(p.label), p.covered ? undefined : p.text)
      say('label', tx(p.label))
      break
    }
    // The app's frame is the app's to draw (witty_screens::Frame); no page holds one.
    case 'KeyLegend': case 'Divider': case 'Spacer': case 'Stack': case 'Split': case 'Frame': break
    default: x satisfies never
  }
  const v = Object.assign(e, { type: x.type, node: x }) as View
  v.children = (x.children || []).map((c) => viewOf(c, depth + 1, x, l, pageTitle))
  return v
}

// slotLabel: what a TimeGrid's slot is read as: its title, what follows, its times, its marks, and that it is on now.
export function slotLabel(p: TimeSlotProps, on: boolean): string {
  const marks: Record<string, string> = { new: t('New'), live: t('Live'), recording: t('Recording'), reminder: t('Reminder set'), encrypted: t('Encrypted'), favourite: t('Favorite') }
  return join(p.title, p.subtitle, p.time, ...(p.flags || []).map((f) => marks[f]), on ? t('On now') : '')
}

// initials: the first letters of a person's first and last names, "AL" for Ana Lima.
export function initials(name: string): string {
  const words = name.replace(/\(.*?\)/g, ' ').split(/[\s\-–]+/).filter((w) => /\p{L}|\p{N}/u.test(w))
  if (!words.length) return name.slice(0, 1).toUpperCase()
  const first = (w: string) => Array.from(w.replace(/^[^\p{L}\p{N}]+/u, ''))[0] || ''
  return (first(words[0]) + (words.length > 1 ? first(words[words.length - 1]) : '')).toUpperCase()
}

// creditGroups: a Credits section's parts in order: cast, guests, then each department.
export const creditGroups = (p: CreditsProps): Required<CreditGroup>[] =>
  (p.groups || []).map((g) => ({ id: g.id, label: tx(g.label), role: g.role || '', total: g.total || 0, shown: g.shown || 0 }))

// CREDITS_FIND_FROM: a Credits section with more people than this has a box to find someone in it.
export const CREDITS_FIND_FROM = 24

// fold: text for matching what someone types: any case, accents and marks ignored ("Noël" is found by "noel").
const fold = (s: string) => s.normalize('NFKD').replace(/\p{M}/gu, '').toLocaleLowerCase()

// creditMatches: whether a person card is found by what was typed in the find box: their name or their part or job
// holds every word typed, in any order.
export function creditMatches(name: string, part: string, query: string): boolean {
  const words = fold(query).split(/\s+/).filter(Boolean)
  if (!words.length) return true
  const hay = fold(name + ' ' + part)
  return words.every((w) => hay.includes(w))
}

// creditLines: which parts of a Credits section share a line, the same rule on every
// client. Parts are taken in order; a part joins the line it follows when its cards fit beside what is already there,
// a separator's width between them; otherwise it starts the next line. A part wider than the line is a line of its
// own and scrolls sideways. `cards` counts each part's cards (Show all's included), `width` is the room for the
// line, `card` and `gap` a card's width and the space between cards, `separator` the room a divider takes.
export function creditLines(parts: { id: string; cards: number }[], width: number, card: number, gap: number, separator: number): string[][] {
  const lines: string[][] = []
  let used = 0
  for (const p of parts) {
    if (p.cards <= 0) continue
    const own = Math.min(width, p.cards * card + (p.cards - 1) * gap)
    const line = lines[lines.length - 1]
    if (line && used > 0 && width > 0 && used + separator + own <= width) {
      line.push(p.id)
      used += separator + own
    } else {
      lines.push([p.id])
      used = own
    }
  }
  return lines
}

// buildPage: the whole of a document as the renderer lays it out.
export function buildPage(doc: Document): PageModel {
  const layout = doc.layout || WEB_LAYOUT
  const title = tx(doc.page.title)
  return { title, layout, root: viewOf(doc.root, 0, undefined, layout, title) }
}

// applyItems: a section's node after a page of items arrived:
// appended, or in place of the ones there; its props as they are now; and where the
// next page is. An answer whose state is `empty` takes the section off the page: null.
/** The address of a grid's items from a letter (`startsAt`), or from a place in them (`cursor`). */
export function itemsAt(url: string, at: { startsAt: string } | { cursor: number }): string {
  const [path, query = ''] = url.split('?')
  const q = new URLSearchParams(query)
  q.delete('cursor')
  q.delete('startsAt')
  for (const [k, v] of Object.entries(at)) q.set(k, String(v))
  return `${path}?${q}`
}

/** Where a grid that was jumped into begins: how many titles stand before it, and how to ask for those. */
export type Jumped = { at: number; step: number; url: string }
export const jumpedOf = (n: Node): Jumped | undefined => (n.props as { from?: Jumped } | undefined)?.from

/** The titles before a jumped grid's first one, put in front of it: `cursor` is where the answer begins. */
export function prependItems(section: Node, answer: SectionItems, cursor: number): Node {
  const from = jumpedOf(section)!
  const had = section.children || []
  const drawn = new Set(had.map((c) => c.id))
  const arrived = (answer.items || []).slice(0, from.at - cursor).filter((c) => !drawn.has(c.id)).map((c) => (c.focus || !c.action ? c : { ...c, focus: { order: 0, group: section.id } }))
  const props: Record<string, unknown> = { ...section.props, from: { ...from, at: cursor } satisfies Jumped }
  if (cursor <= 0) delete props.from
  return { ...section, props, children: [...arrived, ...had] } as Node
}

export function applyItems(section: Node, answer: SectionItems, asked?: string): Node | null {
  if (answer.state === 'empty' && !answer.items?.length && !answer.props?.emptyText) return null
  const had = section.state === 'deferred' || section.state === 'error' || answer.replace ? [] : section.children || []
  const props: Record<string, unknown> = { ...section.props, ...answer.props }
  if (answer.next) props.more = { ...moreOf(section), url: answer.next } satisfies More
  else delete props.more
  // Items from a letter say where they begin; any others that take the place of what was drawn begin at the start.
  if (answer.replace) {
    const at = (answer as SectionItems & { cursor?: number }).cursor ?? 0
    if (at > 0 && asked) props.from = { at, step: Math.max(1, answer.items?.length ?? 0), url: asked } satisfies Jumped
    else delete props.from
  }
  // Cards that arrive later join the section's focus group at the end, in the order sent.
  const arrived = (answer.items || []).map((c) => (c.focus || !c.action ? c : { ...c, focus: { order: 0, group: section.id } }))
  const next = { ...section, props, children: [...had, ...arrived] } as Node
  if (answer.state === 'empty' || answer.state === 'error') next.state = answer.state
  else delete next.state
  return next
}


/** The filters that stay on a FilterBar's row where the page also has "More filters" (app/screens/MoreFilters.tsx). */
export const ROW_FILTERS = ['genre', 'decade', 'watched']
