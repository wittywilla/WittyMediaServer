// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A server-driven page, drawn: the document's tree, laid out (model.ts) and drawn (render/), with its focus, its
// sections' further items and its pressed things handed to whoever draws it (handlers). Loading pages and acting on them
// is the app's: the old shell's SduiPage, the app's app/screens.

import { HeadingEnd, setOver, useOver } from './overHead'
import { foundNothing } from './playModel'
import { bringCard } from './render/longGrid'
import { useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from 'react'
import { EmptyState } from '../ui/EmptyState'
import { slot } from './host'
import { IconInfo, IconMore } from '../icons'
import { Menu } from '../ui/Menu'
import { type Device } from './device'
import { focusMap, next as nextFocus, timeAt, type Dir } from './focus'
import { LookContext, uprightCards } from './uprightCards'
import { buildPage, buttonsOf, cardGap, firstOf, moreOf, sectionGap, withoutLaunch } from './model'
import { Ctx, GreetingButtons, PressContext, px, stop, type PageCtx, type PressCtx } from './render/context'
import { ActionButtons, scopeStyle, Sections } from './render/components'
import { isLoose, looseStop, nextLine, standIn, stopBeside } from './loose'
import { setPageMove } from '../tv'
import { announce } from '../announce'
import type { ActionButton, Document, Node } from './screens'
import { setPageDock, setPageDocument, setPageRegions } from './regions'
import { t, tn, said, tx, bidi } from '../i18n'
import { setWords } from './words'
import { useInSettings } from '../app/shared/settings/open'
import './sdui.css'
import './play.css'

// The layout step (model.ts) is also run by node's tests, so it is handed the app's words here.
setWords(t, tn, tx, bidi, said)

// ---------------------------------------------------------------- the tree, changed without changing it

export function replaceNode(root: Node, id: string, fn: (n: Node) => Node | null): Node {
  if (root.id === id) return fn(root) || root
  if (!root.children?.length) return root
  let changed = false
  const kids: Node[] = []
  for (const c of root.children) {
    if (c.id === id) { const r = fn(c); changed = true; if (r) kids.push(r); continue }
    const r = replaceNode(c, id, fn)
    if (r !== c) changed = true
    kids.push(r)
  }
  return changed ? { ...root, children: kids } : root
}

export function findNode(root: Node, id: string): Node | null {
  if (root.id === id) return root
  for (const c of root.children || []) { const hit = findNode(c, id); if (hit) return hit }
  return null
}

// carryOver: the page came again while some of it had been filled in here (a row that
// arrived later, a grid scrolled three pages down). What was drawn stays until the new
// page has it differently, so nothing flickers back to grey.
export function carryOver(fresh: Document, drawn: Document | null): Document {
  if (!drawn || fresh.page.id !== drawn.page.id) return fresh
  const walk = (n: Node): Node => {
    const was = n.state === 'deferred' || (moreOf(n) && n.children?.length) ? findNode(drawn.root, n.id) : null
    if (was && was.type === n.type) {
      if (n.state === 'deferred' && was.state !== 'deferred' && was.state !== 'error') return was
      const a = n.children || [], b = was.children || []
      if (n.state !== 'deferred' && b.length > a.length && a.every((c, i) => c.id === b[i].id)) return { ...n, children: [...a, ...b.slice(a.length)], props: { ...n.props, more: moreOf(was) } } as Node
    }
    if (!n.children?.length) return n
    const kids = n.children.map(walk)
    return kids.some((k, i) => k !== n.children![i]) ? { ...n, children: kids } : n
  }
  const root = walk(fresh.root)
  return root === fresh.root ? fresh : { ...fresh, root }
}

// seasonsFirst: a title's page with its episodes right after its header.
export function seasonsFirst(root: Node): Node {
  const kids = root.children || []
  const from = kids.findIndex((c) => c.type === 'SeasonList'), head = kids.findIndex((c) => c.type === 'DetailHeader')
  if (head < 0 || from <= head + 1) return root
  const rest = kids.filter((_, i) => i !== from)
  return { ...root, children: [...rest.slice(0, head + 1), kids[from], ...rest.slice(head + 1)] } as Node
}

// withoutGreeting: a television's Home starts with titles. Its greeting line is left out, and the line's buttons stand in
// the page's first section, whose ID comes back with them. With no section that can take them they stay where they were.
const TAKES = new Set(['Hero', 'Shelf', 'Carousel', 'List', 'NumberedRow', 'Grid'])
export function withoutGreeting(root: Node): { root: Node; at: string; buttons: ActionButton[] } {
  const isLine = (c: Node) => c.type === 'Text' && c.props?.role === 'pageTitle'
  const kids = root.children || []
  const line = kids.find((c) => isLine(c) || (c.type === 'Stack' && !!c.children?.some(isLine)))
  if (!line) return { root, at: '', buttons: [] }
  const rest = (line.children || []).filter((c) => !isLine(c))
  const host = kids.find((c) => c !== line && TAKES.has(c.type))
  const taken = !!host && rest.every((c) => c.type === 'Button' && !!c.action)
  const children = kids.flatMap((c) => (c !== line ? [c] : taken || !rest.length ? [] : [{ ...line, children: rest } as Node]))
  const buttons = taken ? rest.map((c) => { const p = (c.props ?? {}) as { label?: string; icon?: string }; return { id: c.id, label: p.label || '', icon: p.icon, action: c.action } as ActionButton }) : []
  return { root: { ...root, children } as Node, at: taken ? host.id : '', buttons }
}

// ---------------------------------------------------------------- drawing a document

/** The kinds of page whose title stands in sight on a television, its tools beside it. */
export const titleOnTv = (kind: string) => kind === 'library' || kind === 'custom' || kind === 'collections'

export type Handlers = Pick<PageCtx, 'act' | 'more' | 'busy' | 'failed' | 'setQuery' | 'menu'>

const NOTHING: Handlers = { act: () => {}, more: () => {}, busy: () => false, failed: () => false, setQuery: () => {}, menu: () => {} }

// PageView: a document, drawn. With no handlers it is a still drawing (the editor's preview).
export function PageView({ doc: sent, device, handlers, width, headTools, children }: { doc: Document; device: Device; handlers?: Handlers; width?: number; headTools?: ReactNode; children?: ReactNode }) {
  // The music library's own look (a music title's header asks for it too).
  useLayoutEffect(() => { if (sent.page.id.startsWith('library-music')) { void import('./music-home.css'); void import('./music-pages.css') } }, [sent.page.id])
  // What a browser can't do is left out before anything is drawn or given focus.
  // A library page's ways to its modules (the server's way-… buttons) are not a row of their own: they are in Manage,
  // or where there is none, among the title row's buttons.
  const look = useContext(LookContext)
  const { doc, ways, ask } = useMemo(() => {
    let root = withoutLaunch(sent.root)
    const way = (c: Node) => sent.page.kind === 'library' && c.type === 'Button' && c.id.startsWith('way-') && !!c.action
    const found = root.children?.filter(way) ?? []
    if (found.length) root = { ...root, children: root.children!.filter((c) => !way(c)) } as Node
    // On a television a show's episodes come right after Play, before its facts and cast: read, drawn and gone to so.
    if (sent.page.kind === 'detail' && sent.layout?.formFactor === 'tv') root = seasonsFirst(root)
    let ask: { at: string; buttons: ActionButton[] } | null = null
    if (sent.page.kind === 'home' && sent.layout?.formFactor === 'tv') { const h = withoutGreeting(root); root = h.root; ask = h.buttons.length ? { at: h.at, buttons: buttonsOf(h.buttons) } : null }
    return { doc: uprightCards(root === sent.root ? sent : { ...sent, root }, look), ways: found, ask }
  }, [sent, look])
  const model = useMemo(() => buildPage(doc), [doc])
  const l = model.layout
  const tv = l.formFactor === 'tv'
  const box = useRef<HTMLDivElement | null>(null)
  const [boxWidth, setBoxWidth] = useState(width || 0)
  useLayoutEffect(() => {
    if (width) { setBoxWidth(width); return }
    const el = box.current
    if (!el) return
    const read = () => setBoxWidth(el.clientWidth)
    read()
    if (typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver(read)
    ro.observe(el)
    return () => ro.disconnect()
  }, [width])
  // A television's page is laid out on a canvas 1920 points wide, whatever the window.
  const canvas = l.canvas?.width || 1920
  const safe = (l.safeArea?.left || 0) + (l.safeArea?.right || 0)
  const pt = tv && boxWidth > 0 ? boxWidth / (canvas - safe) : 1
  const cols = useRef<Record<string, number>>({})
  const inert = !handlers
  const h = handlers || NOTHING
  const reducedMotion = !!l.reducedMotion || device.capabilities.includes('reducedMotion')
  const ctx = useMemo<PageCtx>(() => ({
    doc, layout: l, device, tv, touch: device.capabilities.includes('touch') && !device.capabilities.includes('pointer'), reducedMotion, pt, inert,
    act: h.act, more: h.more, busy: h.busy, failed: h.failed, setQuery: h.setQuery, menu: h.menu,
    columns: (id, n) => { cols.current[id] = n },
  }), [doc, l, device, tv, reducedMotion, pt, inert, h.act, h.more, h.busy, h.failed, h.setQuery, h.menu])
  // What cards need to be pressed, the same from one page of items to the next (render/context.tsx).
  const latest = useRef(h)
  useLayoutEffect(() => { latest.current = h })
  const press = useMemo<PressCtx>(() => ({
    act: (a, from) => latest.current.act(a, from), menu: (card, at) => latest.current.menu(card, at), inert, externalLinks: l.externalLinks,
  }), [inert, l.externalLinks])

  // A page whose sections have all taken themselves off (each had nothing to show) says so, instead of a title over a blank page.
  const [blank, setBlank] = useState(false)
  useEffect(() => {
    const el = box.current
    if (!el || inert) return
    // The title row's own buttons (New collection, Customize this page) and a television's key hints are not the page's content: with them counted,
    // a page the server sent no sections for (an empty Collections in Compact, Classic Cable, Retro) stayed blank.
    const look = () => setBlank(!Array.from(el.querySelectorAll('section, .hub, a, button, img, canvas, video, input, select, [role], [aria-busy=true], .sdui-draft, .sdui-screentime, .ui-notice, .sdui-text:not(:empty)')).some((x) => !x.closest('.sdui-nothing, .sdui-title-row, .sdui-dock')))
    // A page that came with no sections at all has nothing to wait for.
    const t = window.setTimeout(look, doc.root.children?.length ? 1500 : 0)
    const mo = new MutationObserver(() => { window.clearTimeout(t); window.setTimeout(look, 600) })
    mo.observe(el, { childList: true, subtree: true })
    return () => { window.clearTimeout(t); mo.disconnect() }
  }, [doc, inert])

  // A pressed poster flies to its title's page, and Play opens on the title's picture (flight.ts).
  useEffect(() => { if (!inert && !reducedMotion) void import('./flight').then((m) => m.install(), () => {}) }, [inert, reducedMotion])

  // The shell's optional regions (status bar, system dock) show what this page gives them, while it shows.
  useEffect(() => { if (inert) return; setPageDocument(doc); return () => setPageDocument(undefined) }, [doc, inert])
  // The dock's height as drawn, for the frame (FrameState.dock): its corner view stands above it.
  useEffect(() => {
    const dock = inert ? null : box.current?.querySelector<HTMLElement>('.sdui-dock')
    if (!dock) return
    const seen = new ResizeObserver(() => setPageDock(dock.getBoundingClientRect().height))
    seen.observe(dock)
    return () => { seen.disconnect(); setPageDock(0) }
  }, [doc, inert])
  useEffect(() => { if (inert) return; setPageRegions(doc.regions && { statusBar: doc.regions.statusBar?.map((s) => (s.text ? { ...s, text: said(s.text) } : s)), systemDock: doc.regions.systemDock?.map((d) => ({ ...d, label: said(d.label) })) }); return () => setPageRegions(undefined) }, [doc.regions, inert])

  // The arrows of a remote, a game pad or the keyboard follow the page's order.
  const left = useRef<Record<string, string>>({})
  useEffect(() => {
    const el = box.current
    if (!el || inert) return
    const map = focusMap(doc.root, (id, sent) => cols.current[id] || sent)
    // A show's episodes are entered on the next one to watch, until focus has been among them.
    const next = buttonsOf(firstOf(doc.root, 'DetailHeader')?.props?.actions).find((b) => b.primary && b.action.type === 'play')?.action.item
    const card = next ? firstOf(doc.root, 'SeasonList')?.children?.find((c) => (c.props as { playId?: string } | undefined)?.playId === next) : undefined
    const list = card && map.stops[map.stopOf[card.id]]
    if (list && !list.members.includes(left.current[list.id])) left.current[list.id] = card.id
    const onFocus = (e: FocusEvent) => {
      const at = (e.target as HTMLElement).closest?.('[data-sdui-focus]')?.getAttribute('data-sdui-focus')
      if (at && map.stopOf[at] !== undefined) left.current[map.stops[map.stopOf[at]].id] = at
    }
    el.addEventListener('focusin', onFocus)
    const release = setPageMove(el, (cur, dir, focus) => movePage(el, cur, dir, focus, focusMap(doc.root, (id, sent) => cols.current[id] || sent, (id) => creditLinesIn(el, id)), left.current))
    return () => { el.removeEventListener('focusin', onFocus); release() }
  }, [doc.root, inert])

  // Make room's total is read out when it changes: it stands away from the button that was pressed.
  const total = (doc.root.children?.find((c) => c.id === 'room-bar')?.children?.[0]?.props as { text?: unknown } | undefined)?.text
  const told = useRef({ page: doc.page.id, total })
  useEffect(() => {
    const was = told.current
    told.current = { page: doc.page.id, total }
    if (!inert && was.page === doc.page.id && was.total !== total && typeof total === 'string') announce(total)
  }, [doc.page.id, total, inert])

  const first = model.root.children[0]
  // Home never shows the word "Home": the menu already says where you are, and under a greeting and over the first
  // row's own heading it made three headings before any content (Classic Cable, Compact, Retro). It stays the page's
  // h1 for screen readers, in every look, with or without a featured picture.
  const homeWithPicture = doc.page.kind === 'home'
  const title = model.root.label || said(doc.page.title)
  // A page whose first row says the page's name (Photos with one library, "Photos") shows that row's heading only:
  // the same word twice, one above the other, reads as a mistake. Only a row that draws its heading counts: Collections'
  // grid is labelled Collections for screen readers but draws no heading, which left the page with no title at all.
  // A native view that draws its own head: the TV guide, or one whose page says so (ownHeading).
  // Others (WittyInk's bookshelf starts with its tabs) are under the page's title, as any other row is (#874).
  const drawsOwnHead = (n: typeof first) => n?.type === 'NativeView' && (n.node.props?.ownHeading === true)
  const sameWords = (a?: string, b?: string) => !!a && !!b && a.trim().toLowerCase() === b.trim().toLowerCase()
  // A page about one thing (a station, an episode): its row of details already shows the page's name under the picture.
  const namedByDetail = !!first && first.type === 'Shelf' && first.node.props?.detail === true && first.children.length === 1 && sameWords((first.children[0] as { text?: { title?: string } }).text?.title, title)
  const nothing = doc.page.kind === 'search' && foundNothing(doc.root, new URLSearchParams(window.location.search).get('q'))
  const inSettings = useInSettings()
  const PageHead = slot('pageHead')
  // A page with no sections keeps its title in sight: nothing else on it says where you are (the empty state under it
  // only says there is nothing yet).
  const ownHeading = homeWithPicture || namedByDetail || first?.type === 'Hero' || first?.type === 'DetailHeader' || drawsOwnHead(first) || (first?.type === 'Text' && first.node.props?.role === 'pageTitle')
    || (!!first && (first.type === 'Shelf' || first.type === 'Grid') && sameWords(first.text?.title, title))
  const style = {
    '--sdui-gap': px(sectionGap(l), pt), '--sdui-card-gap': px(cardGap(l), pt), '--sdui-dock-h': px(l.dock.height, pt), '--sdui-text-hint': tv ? px(l.dock.hintSize, pt) : l.dock.hintSize / 16 + 'rem', '--section-gap': px(sectionGap(l), pt), '--sdui-pt': String(pt),
    '--sdui-xs': px(l.spacing.xs || 4, pt), '--sdui-s': px(l.spacing.s || 8, pt), '--sdui-m': px(l.spacing.m || 16, pt), '--sdui-l': px(l.spacing.l || 24, pt), '--sdui-xl': px(l.spacing.xl || 48, pt),
    // Its text sizes: on a television in its own points; elsewhere in rem, so that larger text chosen in the browser counts.
    ...Object.fromEntries(Object.entries(l.text).map(([role, size]) => [`--sdui-text-${role}`, tv ? px(size, pt) : size / 16 + 'rem'])),
    ...scopeStyle(doc.theme), ...scopeStyle(doc.root),
  } as CSSProperties
  // Opened inside Settings (pages/settings/open.ts), the page has Settings' head, as every Settings page does.
  // A television's menu names Home and Search, so their titles are only read out. A library's page keeps its title in
  // sight (its tools sit beside it), and so does every page under More, a module's included: the menu says only "More".
  const head = title && (inSettings && !tv && PageHead ? <PageHead title={title} /> : <h1 className={(tv && !titleOnTv(doc.page.kind)) || ownHeading ? 'sr-only' : 'sdui-page-title'}>{title}</h1>)
  // The page's own buttons stand in its title's row, before the app's.
  const actions = buttonsOf(model.root.type === 'Page' ? model.root.node.props?.actions : undefined)
  // Over a view that draws the heading itself there is no row of ours: the buttons lie over the view's first row, at its
  // end, and the view is told how wide they are.
  const over = !inert && drawsOwnHead(first) && !(inSettings && !tv && PageHead)
  const [end, setEnd] = useState<HTMLDivElement | null>(null)
  const [endWidth, setEndWidth] = useState(0)
  useLayoutEffect(() => {
    if (!end) return
    setOver({ at: end })
    const read = () => setEndWidth(Math.ceil(end.getBoundingClientRect().width))
    read()
    const ro = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(read)
    ro?.observe(end)
    return () => { ro?.disconnect(); setEndWidth(0); setOver({ at: null }) }
  }, [end])
  const listed = useOver().menu
  const act = useRef(h.act)
  useLayoutEffect(() => { act.current = h.act })
  const wayEntries = useMemo(() => ways.map((c) => ({ id: c.id, label: tx(String((c.props as { label?: unknown } | undefined)?.label ?? '')), open: () => { void act.current(c.action!) } })), [ways])
  useEffect(() => {
    if (inert || !wayEntries.length) return
    setOver({ ways: wayEntries })
    return () => setOver({ ways: [] })
  }, [wayEntries, inert])
  // Several ways, or a narrow page, are one "More" button: a button for each module crowded the title out of its row.
  const wayButtons = listed || !wayEntries.length ? null
    : wayEntries.length === 1 && l.breakpoint !== 'compact' ? <button type="button" className="btn sm" onClick={wayEntries[0].open}>{wayEntries[0].label}</button>
    : <Menu label={t('More')} items={wayEntries.map((w) => ({ key: w.id, label: w.label, onSelect: w.open }))} trigger={(p) => <button {...p} type="button" className="btn sm icon" aria-label={t('More')} title={t('More')}><IconMore size={16} /></button>} />
  const own = actions.length > 0 || !!wayButtons
  const pageButtons = <>{actions.length ? <ActionButtons buttons={actions} view={model.root} className="screen-title-tools" /> : null}{wayButtons}</>
  return (
    <Ctx.Provider value={ctx}>
      <PressContext.Provider value={press}>
      <div ref={box} className={`sdui ff-${l.formFactor} bp-${l.breakpoint} density-${l.density || 'comfortable'} kind-${doc.page.kind}` + (inert ? ' inert' : '') + (nothing ? ' found-nothing' : '')} style={style}
        data-sdui-page={doc.page.id} data-node={model.root.id} data-type="Page" data-scope={model.root.scope || doc.theme?.scope || undefined} data-root-scope={model.root.scope} data-focus-engine={l.focusEngine ? '' : undefined} data-page-scope={doc.theme?.scope || undefined} data-source={doc.meta?.source === 'draft' ? 'draft' : undefined}>
        {/* Opened inside Settings (pages/settings/open.ts), the page has Settings' head, as every Settings page does. */}
        {over ? (
          <div className="sdui-title-row sdui-over">{head}<div ref={setEnd} className="sdui-over-end" {...(own ? stop(model.root) : {})}>{pageButtons}{headTools}</div></div>
        ) : own ? (
          <div className="sdui-title-row">{head}<div className="sdui-title-end" {...stop(model.root)}>{pageButtons}{headTools}</div></div>
        ) : headTools ? <div className="sdui-title-row">{head}{headTools}</div> : head}
        {children}
        <HeadingEnd.Provider value={over ? endWidth : 0}><GreetingButtons.Provider value={ask}><Sections views={model.root.children} /></GreetingButtons.Provider></HeadingEnd.Provider>
        {/* A title's own facts, where else it is listed and the small print go here, after its episodes, cast and more like it (DetailExtras). */}
        {doc.page.kind === 'detail' && <div className="sdui-page-end" data-sdui-end />}
        {blank && <div className="sdui-nothing"><EmptyState icon={<IconInfo />} title={t('Nothing here yet')} text={t('When there is something for this page, it will appear here. Check back after you add media or turn a module on.')} /></div>}
      </div>
      </PressContext.Provider>
    </Ctx.Provider>
  )
}

// menuBeside: whether a menu stands on the page's starting side for left to go to: the old shell's sidebar, or the
// server's menu drawn by the frame (a stop of it wholly before the page's start).
function menuBeside(page: HTMLElement): boolean {
  if (document.querySelector('.sidebar:not([aria-hidden=true])')) return true
  const box = page.getBoundingClientRect()
  const rtl = getComputedStyle(page).direction === 'rtl'
  return Array.from(document.querySelectorAll<HTMLElement>('.sdui-frame-stop')).some((s) => {
    const r = s.getBoundingClientRect()
    return r.width > 0 && (rtl ? r.left >= box.right - 1 : r.right <= box.left + 1)
  })
}

// movePage: one press of an arrow on a server-driven page. true: focus moved (or stays,
// at the end of a row); undefined: nothing on this page that way, so whatever is around
// the page may have the key.
// Which parts of a Credits section share each line, as drawn (render/components.tsx, CreditsView).
function creditLinesIn(page: HTMLElement, id: string): string[][] | undefined {
  const section = page.querySelector(`[data-credits-for="${CSS.escape(id)}"]`)
  if (!section) return undefined
  return Array.from(section.querySelectorAll<HTMLElement>('[data-credits-line]')).map((l) => Array.from(l.querySelectorAll<HTMLElement>('[data-credits-part]')).map((p) => p.dataset.creditsPart || ''))
}

// What a television draws as a column beside the page's own (Make room's picked titles, a show's facts). A press sideways
// past the end of a row, of the tabs or of a title's buttons goes into it, and back to where that was; up and down stay in it.
const BESIDE = ':scope > [data-sdui-section="room-bar"], :scope.kind-detail:has(> .sdui-seasons) > .sdui-table[data-look="facts"]'
const cameFrom = new WeakMap<HTMLElement, HTMLElement>()
function moveBeside(page: HTMLElement, cur: HTMLElement, dir: Dir, focus: (el: HTMLElement) => void): boolean | undefined {
  const side = page.classList.contains('ff-tv') ? page.querySelector<HTMLElement>(BESIDE) : null
  if (!side) return undefined
  const buttons = (el: Element) => Array.from(el.querySelectorAll<HTMLElement>('a[href], button:not([disabled])')).filter((x) => !x.hasAttribute('data-nav-skip') && x.getClientRects().length > 0)
  const toSide = getComputedStyle(page).direction === 'rtl' ? 'left' : 'right'
  if (side.contains(cur)) {
    const all = buttons(side)
    const at = all.indexOf(cur)
    if (dir === 'down') { if (all[at + 1]) focus(all[at + 1]); return true }
    if (dir === 'up') { if (!all[at - 1]) return undefined; focus(all[at - 1]); return true }
    if (dir === toSide) return true
    const was = cameFrom.get(side)
    const back = was?.isConnected && was.getClientRects().length ? was : page.querySelector<HTMLElement>('.sdui-list a[href], .sdui-list button, .sdui-tabs [aria-selected=true]')
    if (back) focus(back)
    return true
  }
  if (dir !== toSide) return undefined
  const line = cur.closest('.sdui-list > li, [data-sdui-head], .sdui-detail .actions, .sdui-detail .screen-way')
  if (!line) return undefined
  const here = buttons(line)
  const next = here[here.indexOf(cur) + 1]
  if (next) { focus(next); return true }
  const first = buttons(side)[0]
  if (!first) return undefined
  cameFrom.set(side, cur)
  focus(first)
  return true
}

// A television's search: the year, the kinds and "Clear recent searches" are one line over the results (tv-mode.css), with
// the keyboard on their starting side. Sideways goes along the line and between it, the results and the keyboard.
function moveInSearch(page: HTMLElement, cur: HTMLElement, dir: Dir, focus: (el: HTMLElement) => void): boolean | undefined {
  if (!page.matches('.ff-tv.kind-search')) return undefined
  const pressable = (within: string) => Array.from(page.querySelectorAll<HTMLElement>(within)).flatMap((x) => (x.matches('button') ? [x] : Array.from(x.querySelectorAll<HTMLElement>('a[href], button:not([disabled]), select:not([disabled])'))))
    .filter((x) => x.tabIndex >= 0 && !x.hasAttribute('data-nav-skip') && x.getClientRects().length > 0)
  const go = (el: HTMLElement | undefined) => { if (el) focus(el); return el ? true : undefined }
  const rtl = getComputedStyle(page).direction === 'rtl'
  const box = (el: HTMLElement) => el.getBoundingClientRect()
  // As the style sheet places them; the kinds scroll within their own part, so where each is now says nothing.
  const line = [':scope > .sdui-filters', ':scope > .sdui-tabs > [data-sdui-head]', ':scope > .btn[data-node="forget"]'].flatMap(pressable)
  const results = () => pressable(':scope > .sdui-tabs > :not([data-sdui-head])')
  const chosen = () => line.find((x) => x.matches('.active, [aria-selected=true]')) ?? line[0]
  const at = line.indexOf(cur)
  const onward = (dir === 'right') !== rtl
  if (at >= 0) {
    if (dir === 'down') return go(results()[0])
    if (dir === 'up') return undefined
    const to = line[at + (onward ? 1 : -1)]
    if (to || onward) { if (to) focus(to); return true }
    return go(page.querySelector<HTMLElement>('[data-sdui-keys] button') ?? undefined)
  }
  if (dir === 'up' && cur.closest('.search-top')) return go(chosen())
  // Up and down the keyboard: the key on the next line nearest above or under this one.
  if ((dir === 'up' || dir === 'down') && cur.closest('[data-sdui-keys]')) {
    const own = box(cur), x = own.left + own.width / 2
    const way = pressable(':scope > .sdui-tv-search').filter((k) => (dir === 'down' ? box(k).top >= own.bottom - 2 : box(k).bottom <= own.top + 2))
    if (!way.length) return dir === 'down' ? true : undefined
    const next = dir === 'down' ? Math.min(...way.map((k) => box(k).top)) : Math.max(...way.map((k) => box(k).top))
    const off = (k: HTMLElement) => Math.max(0, box(k).left - x, x - box(k).right)
    return go(way.filter((k) => Math.abs(box(k).top - next) < 4).reduce((best, k) => (off(k) < off(best) ? k : best)))
  }
  // From the end of the keyboard's lines: to what stands level with them, or nearest to that.
  if (onward && (dir === 'left' || dir === 'right') && cur.closest('[data-sdui-keys]')) {
    const own = box(cur), y = own.top + own.height / 2
    const further = pressable('[data-sdui-keys]').some((x) => { const b = box(x); return b.top < y && b.bottom > y && (rtl ? b.right <= own.left : b.left >= own.right) })
    if (further) return undefined
    const off = (x: HTMLElement) => { const b = box(x); return Math.max(0, b.top - y, y - b.bottom) }
    const near = [...line, ...results()].filter((x) => box(x).bottom > 0 && box(x).top < window.innerHeight).reduce<HTMLElement | undefined>((best, x) => (!best || off(x) < off(best) ? x : best), undefined)
    return go(near && line.includes(near) ? chosen() : near)
  }
  return undefined
}

type Move = (page: HTMLElement, cur: HTMLElement, dir: Dir, focus: (el: HTMLElement) => void, map: ReturnType<typeof focusMap>, left: Record<string, string>) => boolean | undefined
// The document's order first; then what the page draws outside that order (loose.ts), if it lies on the way.
const movePage: Move = (page, cur, dir, focus, map, left) => {
  // Picking title after title: up and down go from one row's button to the next's.
  const row = dir === 'up' || dir === 'down' ? cur.closest('.sdui-item-actions') && cur.closest('[id^="sdui-in-room-"] > .sdui-list > li') : null
  const other = (dir === 'down' ? row?.nextElementSibling : row?.previousElementSibling)?.querySelector<HTMLElement>('.sdui-item-actions button')
  if (other) { focus(other); return true }
  const aside = moveBeside(page, cur, dir, focus)
  if (aside !== undefined) return aside
  const found = moveInSearch(page, cur, dir, focus)
  if (found !== undefined) return found
  if (dir !== 'up' && dir !== 'down') return moveInOrder(page, cur, dir, focus, map, left)
  let goal: HTMLElement | null = null
  let done: boolean | undefined
  if (isLoose(cur)) {
    // A card drawn in a section's place stands where that section does in the order.
    const own = cur.closest('[data-sdui-section]')?.getAttribute('data-sdui-section') || ''
    const id = map.stopOf[own] !== undefined ? nextFocus(map, own, dir, left) : stopBeside(page, cur, dir)
    const stop = id ? map.stops[map.stopOf[id]] : undefined
    const was = stop && left[stop.id]
    const to = stop ? (was && stop.members.includes(was) ? was : id!) : null
    const at = () => (to ? page.querySelector<HTMLElement>(`[data-sdui-focus="${CSS.escape(to)}"]`) : null)
    if (to && !at()) bringCard(to)
    const el = at()
    goal = el?.hasAttribute('data-sdui-stop') ? el.querySelector<HTMLElement>('[data-tv-first]') || el.querySelector<HTMLElement>('a[href], button:not([disabled])') : el
    done = goal ? true : undefined
  } else done = moveInOrder(page, cur, dir, (el) => { goal = el }, map, left)
  if (done && !goal) return done
  const section = cur.closest('[data-sdui-section]')
  const loose = section && goal && section.contains(goal) ? null : looseStop(page, cur, goal, dir)
  // The document's own part is put away and something is drawn in its place: that, then.
  const to = loose || (goal && !(goal as HTMLElement).getClientRects().length ? standIn(goal) : null) || goal
  if (to) { focus(to); return true }
  return done
}

function moveInOrder(page: HTMLElement, cur: HTMLElement, dir: Dir, focus: (el: HTMLElement) => void, map: ReturnType<typeof focusMap>, left: Record<string, string>): boolean | undefined {
  const drawnNow = (id: string) => page.querySelector<HTMLElement>(`[data-sdui-focus="${CSS.escape(id)}"]`)
  // A long grid leaves out the cards far from the window (render/longGrid.ts): one that is gone to is put back first.
  const byId = (id: string) => { const el = drawnNow(id); if (el) return el; bringCard(id); return drawnNow(id) }
  const parts = (stop: HTMLElement) => Array.from(stop.querySelectorAll<HTMLElement>('a[href], button:not([disabled]), input:not([disabled]), select:not([disabled])')).filter((el) => !el.hasAttribute('data-nav-skip') && (el.tabIndex >= 0 || el.matches('.sdui-season')) && el.getClientRects().length > 0)
  const into = (id: string | null): boolean | undefined => {
    if (!id) return undefined
    const el = byId(id)
    if (!el) return undefined
    // A stop with parts of its own (a spotlight, a title's header) starts on its main one.
    if (el.hasAttribute('data-sdui-stop')) {
      const inside = parts(el)
      const to = inside.find((x) => x.matches('[data-tv-first]')) || inside[0]
      if (!to) return undefined
      focus(to)
      return true
    }
    focus(el)
    return true
  }
  const sideways = (list: HTMLElement[]): boolean | undefined => {
    const i = list.indexOf(cur)
    const to = list[i + (dir === 'right' ? 1 : -1)]
    if (to) { focus(to); return true }
    return dir === 'right' || !menuBeside(page) ? true : undefined
  }
  // Seasons drawn as numbers stand on several lines: up and down go to the nearest number on the next one, then on.
  const numbers = dir === 'up' || dir === 'down' ? cur.closest<HTMLElement>('.many > * > .sdui-season-tabs') : null
  if (numbers) {
    const at = cur.getBoundingClientRect(), x = at.left + at.width / 2
    const way = Array.from(numbers.children).filter((el) => { const r = el.getBoundingClientRect(); return dir === 'down' ? r.top >= at.bottom - 2 : r.bottom <= at.top + 2 })
    const far = (el: Element) => { const r = el.getBoundingClientRect(); return Math.abs(r.top - at.top) * 100 + Math.abs(r.left + r.width / 2 - x) }
    if (way.length) { focus(way.reduce((a, b) => (far(b) < far(a) ? b : a)) as HTMLElement); return true }
  }
  // Inside a stop: its own buttons or fields, in the order given.
  const stop = cur.closest<HTMLElement>('[data-sdui-stop]')
  if (stop && page.contains(stop)) {
    const id = stop.getAttribute('data-sdui-stop')!
    if (dir === 'left' || dir === 'right') {
      const keys = cur.closest('[data-sdui-keys]')
      if (keys) return undefined // a keyboard of letters is a grid of its own
      const list = parts(stop)
      const i = list.indexOf(cur)
      const to = list[i + (dir === 'right' ? 1 : -1)]
      if (to) { focus(to); return true }
      // Past the ends of a spotlight's buttons: the next or previous title.
      const dots = Array.from(stop.querySelectorAll<HTMLElement>('[data-sdui-slide]'))
      if (dots.length > 1) {
        const at = dots.findIndex((d) => d.getAttribute('aria-current') === 'true')
        dots[(at + (dir === 'right' ? 1 : -1) + dots.length) % dots.length].click()
        requestAnimationFrame(() => { const again = parts(stop); (again.find((x) => x.matches('[data-tv-first]')) || again[0])?.focus({ preventScroll: true }) })
        return true
      }
      return sideways(list)
    }
    if (cur.closest('[data-sdui-keys]')) return undefined
    // Its own lines first: a title's buttons, then More, then its genres.
    const line = nextLine(cur, parts(stop).filter((x) => !x.matches('[data-sdui-slide]')), dir)
    if (line) { focus(line); return true }
    // From a show's header the seasons come before their episodes, on the chosen one.
    const chosen = dir === 'down' ? page.querySelector<HTMLElement>('.many .sdui-season.active') : null
    if (chosen && stop.closest('.sdui-detail')) { focus(chosen); return true }
    return into(nextFocus(map, id, dir, left))
  }
  // A row's heading (its See all, a show's seasons): beside the row, above its cards.
  const head = cur.closest<HTMLElement>('[data-sdui-head]')
  if (head && page.contains(head)) {
    const section = head.parentElement
    const member = section?.querySelector<HTMLElement>('[data-sdui-focus]:not([data-sdui-stop])')
    const memberId = member?.getAttribute('data-sdui-focus') || ''
    if (dir === 'left' || dir === 'right') return sideways(parts(head))
    if (dir === 'down') {
      if (!member || map.stopOf[memberId] === undefined) return undefined
      const group = map.stops[map.stopOf[memberId]]
      return into(left[group.id] && group.members.includes(left[group.id]) ? left[group.id] : group.members[0])
    }
    if (!memberId || map.stopOf[memberId] === undefined) return undefined
    const above = map.stops[map.stopOf[memberId] - 1]
    return above ? into(left[above.id] && above.members.includes(left[above.id]) ? left[above.id] : above.members[0]) : undefined
  }
  const id = cur.closest('[data-sdui-focus]')?.getAttribute('data-sdui-focus')
  if (!id || map.stopOf[id] === undefined) return undefined
  let to = nextFocus(map, id, dir, left)
  // A stop the page doesn't draw as one (a fact's name) is passed over, not the end of the page.
  if (dir === 'up' || dir === 'down') for (let n = map.stops.length; to && n > 0 && !byId(to); n--) to = nextFocus(map, to, dir, left)
  const here = map.stops[map.stopOf[id]]
  // Up from the page's first list: its heading's own buttons, before the menu.
  if (dir === 'up' && !to) {
    const own = drawnNow(id)?.closest('[data-sdui-section]')?.querySelector<HTMLElement>(':scope > .hub-head .sdui-head-buttons :is(a, button)')
    if (own && own.getClientRects().length) { focus(own); return true }
  }
  if (here.kind === 'time') {
    if (dir === 'up' || dir === 'down') left[here.id + '@'] = String(timeAt(here, id, left))
    // Past the edge of a schedule its window of time moves on (render/TimeGrid.tsx), where the page lets it.
    else if (to === null) {
      const rtl = getComputedStyle(page).direction === 'rtl'
      const row = here.times![here.members.indexOf(id)].row
      byId(id)?.closest('.sdui-guide[data-shifts]')?.dispatchEvent(new CustomEvent('sdui-shift', { detail: { dir: (dir === 'right') !== rtl ? 'later' : 'earlier', row } }))
      return true
    }
  }
  if (to === null) {
    if (dir === 'left') return menuBeside(page) ? undefined : true
    if (dir === 'right') return true
    return undefined
  }
  // Up out of a group's first row: its own heading first, where that has something to press. A section of several
  // rows (cast and crew, a row for each part) goes up its own rows before that.
  const section = byId(id)?.closest('[data-sdui-section], .sdui-tabs')
  const target = byId(to)
  if (dir === 'up' && map.stopOf[to] !== map.stopOf[id] && !(target && section?.contains(target))) {
    const own = section?.querySelector<HTMLElement>(':scope > [data-sdui-head]')
    const pressable = own ? parts(own) : []
    if (pressable.length) { focus(pressable.find((x) => x.matches('.sdui-season.active')) || pressable.find((x) => x.matches('.active, [aria-selected=true], [aria-checked=true], [aria-pressed=true]')) || pressable[0]); return true }
  }
  return into(to)
}

