// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Draws the app's frame (the menu and the regions around a page) exactly where witty-screens' Frame put it, so the
// browser's frame is the apps' frame, in every look and menu style (WittyModule docs/screens/README.md, "The frame").
// The scene's pieces are painted in order, hidden from readers; over them, what can be selected is real links and
// buttons, inside the landmarks and lists the scene's access names, in the frame's focus order.

import { Fragment, useLayoutEffect, useMemo, useRef, type CSSProperties, type ReactNode } from 'react'
import { ICON_PATHS } from '../iconPaths'
import { keyOf, runs, type Access, type Piece, type Rect, type Scene, type Stop } from './scene'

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
}

const at = (r: Rect, from?: Rect): CSSProperties => ({ position: 'absolute', left: r.x - (from?.x || 0), top: r.y - (from?.y || 0), width: r.w, height: r.h })

function PieceView({ p, rightToLeft, from }: { p: Piece; rightToLeft?: boolean; from?: Rect }) {
  const q = p.paint
  // A piece that shows only on focus, hover or press says so; FrameView turns it on without drawing the frame again.
  const box = at(p.rect, from)
  const only = p.when && p.when !== 'always' ? { 'data-when': p.when, 'data-part': p.part || undefined } : {}
  switch (q.kind) {
    case 'box': return <div data-node={p.node} {...only} data-kind="box" style={{ ...box, background: q.fill, borderRadius: q.corner, boxShadow: q.thick ? `inset 0 0 0 ${q.thick}px ${q.line}` : undefined }} />
    case 'fade': return <div data-node={p.node} {...only} data-kind="fade" style={{ ...box, borderRadius: q.corner, background: `linear-gradient(${q.down ? 'to bottom' : 'to inline-end'}, ${q.from}, ${q.to})` }} />
    case 'text': return (
      <div data-node={p.node} {...only} data-kind="text" style={{ ...box, color: q.colour, fontFamily: 'var(--font)', fontSize: q.style.size, fontWeight: q.style.weight, lineHeight: q.style.line + 'px',
        whiteSpace: 'pre', overflow: 'hidden', textOverflow: 'ellipsis', 
        // A library's name keeps its digits and dashes where they are, whatever the language of the menu around it. Its
        // own direction must not move it, so the side it is on is said outright.
        unicodeBidi: 'plaintext', textAlign: q.align === 'centre' ? 'center' : (q.align === 'end') === !!rightToLeft ? 'left' : 'right' }}>{q.text}</div>
    )
    case 'icon': {
      const d = (ICON_PATHS as Record<string, string>)[q.name]
      return d ? <svg data-node={p.node} {...only} style={box} viewBox="0 0 24 24" fill={q.colour}><path d={d} /></svg> : null
    }
    case 'picture': return <img data-node={p.node} {...only} alt="" src={q.url} style={{ ...box, objectFit: q.fill ? 'cover' : 'contain', borderRadius: q.corner, background: q.before }} />
    case 'code': return null
  }
}

export default function FrameView({ scene, rightToLeft, onPick, hrefOf, parts = [] }: Props) {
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
  // A menu longer than its room scrolls. The links and buttons are what scrolls, so wheel, touch, keys and focus are the
  // browser's own; the paint under them is moved to the same place, without drawing the frame again.
  const reach = useRef<HTMLDivElement>(null)
  const follow = (n: number) => {
    const from = reach.current?.querySelector<HTMLElement>(`[data-frame-scroll="${n}"]`)
    if (!from) return
    const down = !!scene.scrollers?.[n]?.down
    const [where, room, all] = down ? [from.scrollTop, from.clientHeight, from.scrollHeight] : [Math.abs(from.scrollLeft), from.clientWidth, from.scrollWidth]
    paint.current?.querySelectorAll<HTMLElement>(`[data-frame-scroll="${n}"]`).forEach((el) => {
      el.classList.toggle('before', where > 1)
      el.classList.toggle('after', where + room < all - 1)
      ;(el.firstElementChild as HTMLElement).style.transform = `translate(${-from.scrollLeft}px, ${-from.scrollTop}px)`
    })
  }
  const current = scene.access.findIndex((a) => a.selected && a.scroller !== undefined)
  const here = current < 0 ? '' : keyOf(scene.access[current])
  // Where the person is is in sight when they arrive there; after that the menu stays as they scrolled it.
  useLayoutEffect(() => { reach.current?.querySelector('[data-frame-scroll] [aria-current=page]')?.scrollIntoView({ block: 'nearest', inline: 'nearest' }) }, [here])
  useLayoutEffect(() => { scene.scrollers?.forEach((_, n) => follow(n)) })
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

  // Entries in their order, those that scroll inside what scrolls them.
  const nodes = (list: number[], from: Rect | undefined, each: (el: ReactNode, i: number) => ReactNode = (el) => el): ReactNode[] =>
    runs(list, (i) => scene.access[i].scroller).flatMap(({ scroller, items }): ReactNode[] => {
      const s = scroller === undefined ? undefined : scene.scrollers?.[scroller]
      if (!s) return items.map((i) => each(node(i, from), i))
      return [
        <div key={'scroll' + scroller} role="presentation" className="sdui-frame-scroll" data-frame-scroll={scroller} data-down={s.down ? '' : undefined} style={at(s.rect, from)} onScroll={() => follow(scroller!)}>
          <span className="sdui-frame-long" style={s.down ? { blockSize: s.content } : { inlineSize: s.content }} />
          {items.map((i) => each(node(i, s.rect), i))}
        </div>,
      ]
    })
  const node = (i: number, from?: Rect): ReactNode => {
    const a: Access = scene.access[i]
    const k = keyOf(a)
    const s = stops.get(i)
    const kids = tree.get(i) || []
    const under = nodes(kids, a.rect)
    const common = { style: at(a.rect, from), 'data-frame-node': a.node, 'data-frame-part': a.part || undefined }
    if (s !== undefined) {
      const stop = scene.stops[s]
      const events = {
        'data-frame-group': stop.focus.group.replace(/^frame\./, ''),
        'aria-label': a.label || undefined,
        'aria-current': a.selected ? (a.role === 'link' ? ('page' as const) : true) : undefined,
        'aria-expanded': a.expanded ?? undefined,
        onFocus: () => show('focused', k), onBlur: () => off('focused', k),
        onPointerEnter: () => show('hovered', k), onPointerLeave: () => { off('hovered', k); off('pressed', k) },
        onPointerDown: () => show('pressed', k), onPointerUp: () => off('pressed', k),
        onClick: (e: React.MouseEvent) => { if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return; e.preventDefault(); onPick(s) },
      }
      const href = a.role === 'link' ? hrefOf?.(stop) : undefined
      // A link that goes somewhere is a link; one with nowhere to go (an action the app carries out) is a button.
      return a.role === 'link' && href
        ? <a key={i} {...common} {...events} href={href} className="sdui-frame-stop">{under}</a>
        : <button key={i} {...common} {...events} type="button" className="sdui-frame-stop" role={a.role === 'button' || a.role === 'link' ? undefined : a.role}>{under}</button>
    }
    switch (a.role) {
      // The arrows enter it on the entry the page belongs to (tv.ts). One that stands down a side is left and entered sideways.
      case 'navigation': return <nav key={i} {...common} aria-label={a.label || undefined} data-nav-group="" data-nav-entry="[aria-current=page]" data-nav-column={a.rect.h > a.rect.w ? '' : undefined}>{under}</nav>
      case 'list': return <div key={i} {...common} role="list" aria-label={a.label || undefined}>{nodes(kids, a.rect, (el, c) => <div key={c} role="listitem" style={{ display: 'contents' }}>{el}</div>)}</div>
      case 'heading 1': case 'heading 2': case 'heading 3': {
        const H = ('h' + a.role.slice(-1)) as 'h1' | 'h2' | 'h3'
        return <H key={i} {...common} className="sdui-frame-say">{a.label}{under}</H>
      }
      default: return <div key={i} {...common} role={a.role === 'text' ? undefined : a.role} className="sdui-frame-say">{a.label}{under}</div>
    }
  }

  return (
    <div className="sdui-frame" dir={rightToLeft ? 'rtl' : 'ltr'}>
      {parts.map((p, n) => <div key={parts.findIndex((o) => o.id === p.id) === n ? p.id : p.id + ':' + n} className="sdui-frame-region" data-frame-region={p.id} style={at({ x: p.rect[0], y: p.rect[1], w: p.rect[2], h: p.rect[3] })} />)}
      <div className="sdui-frame-paint" aria-hidden="true" ref={paint}>{runs(scene.pieces, (p) => p.scroller).map(({ scroller, items }, r) => {
        const s = scroller === undefined ? undefined : scene.scrollers?.[scroller]
        const drawn = items.map((p, i) => <PieceView key={i} p={p} from={s?.rect} rightToLeft={rightToLeft} />)
        return s ? <div key={r} className="sdui-frame-scroll" data-frame-scroll={scroller} data-down={s.down ? '' : undefined} style={at(s.rect)}><div>{drawn}</div></div> : <Fragment key={r}>{drawn}</Fragment>
      })}</div>
      <div className="sdui-frame-access" ref={reach}>{nodes(tree.get(-1) || [], undefined)}</div>
    </div>
  )
}
