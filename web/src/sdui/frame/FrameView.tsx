// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Draws the app's frame (the menu and the regions around a page) exactly where witty-screens' Frame put it, so the
// browser's frame is the apps' frame, in every look and menu style (WittyModule docs/screens/README.md, "The frame").
// The scene's pieces are painted in order, hidden from readers; over them, what can be selected is real links and
// buttons, inside the landmarks and lists the scene's access names, in the frame's focus order.

import { useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from 'react'
import { legible } from '../../brandStyle'
import { ICON_PATHS } from '../iconPaths'
import { cutTo, furthest, moved, scrolledTo } from './scrolls'
import { keyOf, type Access, type Piece, type Rect, type Scene, type Stop } from './scene'

type Props = {
  scene: Scene
  rightToLeft?: boolean
  // A stop was chosen: the app does what the frame says (Frame::pick), from its index in scene.stops.
  onPick: (stop: number) => void
  // Where a stop that goes somewhere links to, for the address a link shows and opens in a new tab.
  hrefOf?: (stop: Stop) => string | undefined
  // The frame's regions and where they are (Frame::parts): the status bar, the brand's row, the menu, a floating
  // search, the key legend and the system dock. Each is a box of its own, which a region's own content can fill.
  parts?: { id: string; rect: number[] }[]
  // A number on an entry, by its node: how it is drawn, and the entry's name with the number said.
  badges?: Record<string, Badge | undefined>
}

export type Badge = { count: string; name: string }

const at = (r: Rect, from?: Rect): CSSProperties => ({ position: 'absolute', left: r.x - (from?.x || 0), top: r.y - (from?.y || 0), width: r.w, height: r.h })

// The app's bell, which the shared icon catalogue doesn't have.
const OWN_ICONS: Record<string, string> = { notifications: 'M12 22c1.1 0 2-.9 2-2h-4a2 2 0 002 2zm6-6v-5c0-3.07-1.64-5.64-4.5-6.32V4a1.5 1.5 0 00-3 0v.68C7.63 5.36 6 7.92 6 11v5l-2 2v1h16v-1z' }

// The server's name in the owner's colours, readable on what each look paints under it (or on the page, where nothing is).
function readable(pieces: Piece[]): Piece[] {
  const under: { r: Rect; on: string[] }[] = []
  return pieces.map((p) => {
    const q = p.paint, r = p.rect
    if (!p.when || p.when === 'always') {
      const fill = q.kind === 'box' ? [q.fill] : q.kind === 'fade' ? [q.from, q.to] : []
      if (fill.length && fill.every((c) => c.length < 9 || c.slice(7).toLowerCase() > 'cc')) under.push({ r, on: fill })
    }
    if (q.kind !== 'text' || p.node !== 'frame.brand') return p
    const x = r.x + r.w / 2, y = r.y + r.h / 2
    const on = under.filter((u) => x >= u.r.x && x <= u.r.x + u.r.w && y >= u.r.y && y <= u.r.y + u.r.h).pop()?.on ?? [getComputedStyle(document.documentElement).getPropertyValue('--bg')]
    return { ...p, paint: { ...q, colour: legible(q.colour, on) } }
  })
}

// The time is never cut off: the frame gives it a box of one size, and a longer way of writing it ("05:30 p. m.") is
// set smaller until it fits.
const TIME = /^\D{0,6}\p{Nd}{1,2}[:.h]\p{Nd}{2}/u
function fitTime(el: HTMLDivElement | null) {
  if (!el) return
  const size = parseFloat(el.style.fontSize)
  if (size && el.scrollWidth > el.clientWidth) el.style.fontSize = `${Math.floor(size * el.clientWidth / el.scrollWidth * 10) / 10}px`
}

// One pixel more for a piece of text, on the side its words don't start from.
const spare = (r: Rect, align: string, rightToLeft?: boolean): CSSProperties =>
  ({ width: r.w + 1, left: align !== 'centre' && (align === 'end') !== !!rightToLeft ? r.x - 1 : r.x })

function PieceView({ p, rightToLeft }: { p: Piece; rightToLeft?: boolean }) {
  const q = p.paint
  // A piece that shows only on focus, hover or press says so; FrameView turns it on without drawing the frame again.
  const box = at(p.rect)
  const only = p.when && p.when !== 'always' ? { 'data-when': p.when, 'data-part': p.part || undefined } : {}
  switch (q.kind) {
    case 'box': return <div data-node={p.node} {...only} data-kind="box" style={{ ...box, background: q.fill, borderRadius: q.corner, boxShadow: q.thick ? `inset 0 0 0 ${q.thick}px ${q.line}` : undefined }} />
    case 'fade': return <div data-node={p.node} {...only} data-kind="fade" style={{ ...box, borderRadius: q.corner, background: `linear-gradient(${q.down ? 'to bottom' : 'to inline-end'}, ${q.from}, ${q.to})` }} />
    case 'text': return (
      // Keyed by what it says, so that each time starts from the box's own size. The box is in whole pixels and the words
      // are not: without a pixel to spare, a word a fraction wider than its box lost its last letters to "…".
      <div key={q.text} ref={TIME.test(q.text) ? fitTime : undefined} data-node={p.node} {...only} data-kind="text" style={{ ...box, ...spare(p.rect, q.align, rightToLeft), color: q.colour, fontFamily: 'var(--font)', fontSize: q.style.size, fontWeight: q.style.weight, lineHeight: q.style.line + 'px',
        whiteSpace: 'pre', overflow: 'hidden', textOverflow: 'ellipsis', 
        // A library's name keeps its digits and dashes where they are, whatever the language of the menu around it. Its
        // own direction must not move it, so the side it is on is said outright.
        unicodeBidi: 'plaintext', textAlign: q.align === 'centre' ? 'center' : (q.align === 'end') === !!rightToLeft ? 'left' : 'right' }}>{q.text}</div>
    )
    case 'icon': {
      const d = (ICON_PATHS as Record<string, string>)[q.name] ?? OWN_ICONS[q.name]
      return d ? <svg data-node={p.node} {...only} style={box} viewBox="0 0 24 24" fill={q.colour}><path d={d} /></svg> : null
    }
    case 'picture': return <img data-node={p.node} {...only} alt="" src={q.url} style={{ ...box, objectFit: q.fill ? 'cover' : 'contain', borderRadius: q.corner, background: q.before }} />
    case 'code': return null
  }
}

export default function FrameView({ scene, rightToLeft, onPick, hrefOf, parts = [], badges }: Props) {
  // What the pointer and the keys are on now. The pieces that show only then are turned on and off in place (a class),
  // not by drawing the frame again: a pointer moving over the menu costs a weak computer nothing.
  const paint = useRef<HTMLDivElement>(null)
  const on = useRef<Record<string, string>>({ focused: '', hovered: '', pressed: '' })
  const show = (when: string, k: string) => {
    const root = paint.current
    if (!root || on.current[when] === k) return
    on.current[when] = k
    const [node, part = ''] = k.split('\u0000')
    root.querySelectorAll<HTMLElement>(`[data-when="${when}"]`).forEach((el) => {
      // A piece for a whole node shows for any of its parts.
      el.classList.toggle('on', !!k && el.dataset.node === node && (!el.dataset.part || el.dataset.part === part))
    })
  }
  const off = (when: string, k: string) => { if (on.current[when] === k) show(when, '') }
  // A new scene keeps what the pointer and the keys are on.
  useLayoutEffect(() => {
    for (const w of Object.keys(on.current)) { const k = on.current[w]; on.current[w] = '\u0001'; show(w, k) }
  })
  // How far each part that is longer than its room has been scrolled, by its node.
  const [far, setFar] = useState<Record<string, number>>({})
  // A side menu that is open is wider than the room it scrolls in when closed: as wide as what is in it.
  const scrollers = useMemo(() => (scene.scrollers || []).map((s, n) => {
    if (!s.down) return s
    const wide = scene.pieces.filter((p) => p.scroller === n).map((p) => p.rect)
    const x = Math.min(s.rect.x, ...wide.map((r) => r.x)), end = Math.max(s.rect.x + s.rect.w, ...wide.map((r) => r.x + r.w))
    return { ...s, rect: { ...s.rect, x, w: end - x } }
  }), [scene.scrollers, scene.pieces])
  const farOf = (n: number) => Math.min(far[scrollers[n].node] || 0, furthest(scrollers[n]))
  // Brings an entry into the seen part, with some of its neighbour, so that there is always a next one to go to.
  const reveal = (a: Access) => {
    const s = a.scroller === undefined ? undefined : scrollers[a.scroller]
    if (!s) return
    setFar((was) => { const to = scrolledTo(s, a.rect, was[s.node] || 0); return to === (was[s.node] || 0) ? was : { ...was, [s.node]: to } })
  }
  // The page's own entry is in sight from the start.
  const here = scene.access.find((a) => a.selected && a.scroller !== undefined)
  useLayoutEffect(() => { if (here) reveal(here) }, [here && keyOf(here), scrollers.length]) // eslint-disable-line react-hooks/exhaustive-deps
  // The wheel, and a finger dragged along it. Bound by hand: the page under it must not scroll as well, and only a
  // listener that isn't passive can say so.
  const root = useRef<HTMLDivElement>(null)
  const live = useRef(scrollers)
  live.current = scrollers
  const long = scrollers.length > 0
  useEffect(() => {
    const el = root.current
    if (!el || !long) return
    let finger: { x: number; y: number } | null = null
    const by = (e: Event, x: number, y: number, dx: number, dy: number) => {
      const box = el.getBoundingClientRect()
      const s = live.current.find((s) => x - box.left >= s.rect.x && x - box.left <= s.rect.x + s.rect.w && y - box.top >= s.rect.y && y - box.top <= s.rect.y + s.rect.h)
      if (!s) return
      const d = s.down ? dy : (Math.abs(dx) > Math.abs(dy) ? dx : dy) * (s.from_right ? -1 : 1)
      e.preventDefault()
      setFar((was) => ({ ...was, [s.node]: Math.max(0, Math.min(furthest(s), (was[s.node] || 0) + d)) }))
    }
    const wheel = (e: WheelEvent) => { if (!e.ctrlKey) by(e, e.clientX, e.clientY, e.deltaX, e.deltaY) }
    const down = (e: TouchEvent) => { finger = e.touches.length === 1 ? { x: e.touches[0].clientX, y: e.touches[0].clientY } : null }
    const drag = (e: TouchEvent) => {
      if (!finger) return
      const { clientX: x, clientY: y } = e.touches[0]
      by(e, x, y, finger.x - x, finger.y - y)
      finger = { x, y }
    }
    el.addEventListener('wheel', wheel, { passive: false })
    el.addEventListener('touchstart', down, { passive: true })
    el.addEventListener('touchmove', drag, { passive: false })
    return () => { el.removeEventListener('wheel', wheel); el.removeEventListener('touchstart', down); el.removeEventListener('touchmove', drag) }
  }, [long])

  // Which stop each of the reader's entries is. One node can be in two places (Home in the menu and in the system
  // dock, Search on the bar and in a group): the first stop of a node goes with its first entry, and so on.
  const stops = useMemo(() => {
    const free = new Map<string, number[]>()
    scene.stops.forEach((s, i) => { const k = keyOf(s); free.set(k, [...(free.get(k) || []), i]) })
    const out = new Map<number, number>()
    scene.access.forEach((a, i) => { const s = free.get(keyOf(a))?.shift(); if (s !== undefined) out.set(i, s) })
    return out
  }, [scene.stops, scene.access])
  // The tree of what readers are told, children under their parent, each in the order focus meets it.
  const tree = useMemo(() => {
    const kids = new Map<number, number[]>()
    scene.access.forEach((a, i) => { const p = a.parent ?? -1; kids.set(p, [...(kids.get(p) || []), i]) })
    const rank = (i: number): number => {
      const s = stops.get(i)
      if (s !== undefined) return s
      const under = kids.get(i) || []
      return under.length ? Math.min(...under.map(rank)) : Number.MAX_SAFE_INTEGER - scene.access.length + i
    }
    for (const [k, v] of kids) kids.set(k, [...v].sort((a, b) => rank(a) - rank(b)))
    return kids
  }, [scene.access, stops])

  const node = (i: number, from?: Rect): ReactNode => {
    const a: Access = scene.access[i]
    const k = keyOf(a)
    const s = stops.get(i)
    const under = (tree.get(i) || []).map((c) => node(c, a.rect))
    const box = at(a.rect, from)
    const row = a.scroller === undefined ? undefined : scrollers[a.scroller]
    if (row) {
      const [dx, dy] = moved(row, farOf(a.scroller!))
      box.left = Number(box.left) + dx
      box.top = Number(box.top) + dy
      // What is scrolled out of sight can't be pressed there, over what stands beside the list.
      box.clipPath = cutTo(row.rect, { ...a.rect, x: a.rect.x + dx, y: a.rect.y + dy })
    }
    const common = { style: box, 'data-frame-node': a.node, 'data-frame-part': a.part || undefined }
    if (s !== undefined) {
      const stop = scene.stops[s]
      const badge = badges?.[a.node]
      const events = {
        'data-frame-group': stop.focus.group.replace(/^frame\./, ''),
        'aria-label': badge?.name || a.label || undefined,
        // A square entry shows only its picture (a narrow side menu): its name comes up under the pointer.
        title: a.rect.w < a.rect.h * 1.4 ? badge?.name || a.label || undefined : undefined,
        'aria-current': a.selected ? (a.role === 'link' ? ('page' as const) : true) : undefined,
        'aria-expanded': a.expanded ?? undefined,
        onFocus: () => { show('focused', k); reveal(a) }, onBlur: () => off('focused', k),
        onPointerEnter: () => show('hovered', k), onPointerLeave: () => { off('hovered', k); off('pressed', k) },
        onPointerDown: () => show('pressed', k), onPointerUp: () => off('pressed', k),
        onClick: (e: React.MouseEvent) => { if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return; e.preventDefault(); onPick(s) },
      }
      const href = a.role === 'link' ? hrefOf?.(stop) : undefined
      // A link that goes somewhere is a link; one with nowhere to go (an action the app carries out) is a button.
      const mark = badge && <span className="sdui-frame-badge" aria-hidden="true">{badge.count}</span>
      return a.role === 'link' && href
        ? <a key={i} {...common} {...events} href={href} className="sdui-frame-stop">{under}{mark}</a>
        : <button key={i} {...common} {...events} type="button" className="sdui-frame-stop" role={a.role === 'button' || a.role === 'link' ? undefined : a.role}>{under}{mark}</button>
    }
    switch (a.role) {
      // The arrows enter it on the entry the page belongs to (tv.ts). One that stands down a side is left and entered sideways.
      case 'navigation': return <nav key={i} {...common} aria-label={a.label || undefined} data-nav-group="" data-nav-entry="[aria-current=page]" data-nav-column={a.rect.h > a.rect.w ? '' : undefined}>{under}</nav>
      case 'list': return <div key={i} {...common} role="list" aria-label={a.label || undefined}>{under.map((u, j) => <div key={j} role="listitem" style={{ display: 'contents' }}>{u}</div>)}</div>
      case 'heading 1': case 'heading 2': case 'heading 3': {
        const H = ('h' + a.role.slice(-1)) as 'h1' | 'h2' | 'h3'
        return <H key={i} {...common} className="sdui-frame-say">{a.label}{under}</H>
      }
      default: return <div key={i} {...common} role={a.role === 'text' ? undefined : a.role} className="sdui-frame-say">{a.label}{under}</div>
    }
  }

  // What is painted, in its order; the pieces of a part that scrolls inside a box that shows only its room.
  const painted: ReactNode[] = []
  const pieces = useMemo(() => readable(scene.pieces), [scene.pieces])
  for (let i = 0; i < pieces.length;) {
    const n = pieces[i].scroller
    const s = n === undefined ? undefined : scrollers[n]
    if (!s) { painted.push(<PieceView key={i} p={pieces[i]} rightToLeft={rightToLeft} />); i++; continue }
    const first = i
    while (i < pieces.length && pieces[i].scroller === n) i++
    const [dx, dy] = moved(s, farOf(n!))
    const more = furthest(s) - farOf(n!) > 1, before = farOf(n!) > 1
    painted.push(
      <div key={first} className="sdui-frame-scroll" data-along={s.down ? undefined : ''} data-more={more || undefined} data-before={before || undefined} data-from-right={s.from_right || undefined} style={{ ...at(s.rect), overflow: 'hidden' }}>
        {/* Moved as one, and from the box's corner, so each piece keeps the place the frame gave it. */}
        <div style={{ position: 'absolute', left: -s.rect.x + dx, top: -s.rect.y + dy }}>{pieces.slice(first, i).map((p, j) => <PieceView key={j} p={p} rightToLeft={rightToLeft} />)}</div>
      </div>)
  }

  return (
    <div className="sdui-frame" ref={root} dir={rightToLeft ? 'rtl' : 'ltr'}>
      {parts.map((p, n) => <div key={parts.findIndex((o) => o.id === p.id) === n ? p.id : p.id + ':' + n} className="sdui-frame-region" data-frame-region={p.id} style={at({ x: p.rect[0], y: p.rect[1], w: p.rect[2], h: p.rect[3] })} />)}
      <div className="sdui-frame-paint" aria-hidden="true" ref={paint}>{painted}</div>
      <div className="sdui-frame-access">{(tree.get(-1) || []).map((i) => node(i))}</div>
    </div>
  )
}
