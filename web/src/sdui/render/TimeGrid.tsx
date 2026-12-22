// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A TimeGrid: a schedule of rows (channels, rooms), each holding what is on when, under a header of times and a line at
// now, with the highlighted row's picture above it, playing live and muted once the highlight settles. Its rules are in
// ../timeGrid.ts; how focus moves over it, in ../focus.ts. What plays in the preview is the app's (slot livePreview).

import { memo, useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type MouseEvent, type PointerEvent, type ReactNode } from 'react'
import { t, tx } from '../../i18n'
import { Select } from '../../ui/Field'
import { slot } from '../host'
import type { ViewOf } from '../model'
import { plan, serverStream } from '../routes'
import type { ChannelPreview, Picture as PictureRef } from '../screens'
import { slotLabel } from '../model'
import { across, gone, isOn, MARKS, place, samePage, shiftAction, shiftTo, windowOf, type Window } from '../timeGrid'
import { ActionMenu } from './CardMenu'
import { drawn, focusOf, usePage, usePress } from './context'
import { sduiIcon } from './icons'

type Draw = (image: PictureRef | undefined, title?: string, contain?: boolean) => ReactNode

// When each page's `now` was first seen, so that the line keeps moving by this device's own clock however wrong it is,
// also on a page drawn again from what was kept.
const seen = new WeakMap<object, number>()

/** The moment it is, in seconds since 1970 by the server's clock. Looked at twice a minute, and not while hidden. */
function useNow(props: { now?: number }): number {
  if (!seen.has(props)) seen.set(props, performance.now())
  const read = () => (props.now ?? 0) + Math.floor((performance.now() - seen.get(props)!) / 1000)
  const [, again] = useState(0)
  useEffect(() => {
    const look = () => { if (!document.hidden) again((n) => n + 1) }
    const id = window.setInterval(look, 30_000)
    document.addEventListener('visibilitychange', look)
    return () => { window.clearInterval(id); document.removeEventListener('visibilitychange', look) }
  }, [])
  // Whole half minutes, so that slots are drawn again only when the line moves.
  const now = read()
  return (props.now ?? 0) + Math.floor((now - (props.now ?? 0)) / 30) * 30
}

const percent = (f: number) => Math.round(f * 1e4) / 100 + '%'

export function TimeGridView({ view, state, picture }: { view: ViewOf<'TimeGrid'>; state: ReactNode; picture: Draw }) {
  const page = usePage()
  const p = view.node.props || {}
  const w = windowOf(p)
  const now = useNow(p)
  const box = useRef<HTMLElement | null>(null)
  const highlight = useRef<(row: string | null) => void>(() => {})
  // Where focus goes once the grid has moved on in time: the row it was on, and the time it was going to.
  const after = useRef<{ row: string; at: number } | null>(null)

  const go = (at: number | 'now') => {
    if (page.inert || !p.shift) return
    if (samePage(p.shift, page.doc.page.route)) page.setQuery({ at: String(at) })
    else page.act(shiftAction(p.shift, at), view)
  }
  const goRef = useRef(go)
  goRef.current = go

  // The arrows ran past an edge (PageView's movePage says so): the window moves that way.
  useEffect(() => {
    const el = box.current
    if (!el || !w || !p.shift) return
    const past = (e: Event) => {
      const { dir, row } = (e as CustomEvent<{ dir: 'earlier' | 'later'; row: string }>).detail
      after.current = { row, at: dir === 'later' ? w.end : w.start - 1 }
      goRef.current(shiftTo(w, dir))
    }
    el.addEventListener('sdui-shift', past)
    return () => el.removeEventListener('sdui-shift', past)
  }, [w?.start, w?.end, !!p.shift]) // eslint-disable-line react-hooks/exhaustive-deps
  useLayoutEffect(() => {
    const to = after.current
    after.current = null
    const row = to && box.current?.querySelector(`[data-node="${CSS.escape(to.row)}"]`)
    if (!row || !to) return
    const stops = Array.from(row.querySelectorAll<HTMLElement>('[data-sdui-focus]'))
    const there = stops.find((s) => Number(s.dataset.start) <= to.at && to.at < Number(s.dataset.end)) || (to.at >= (w?.start ?? 0) ? stops[0] : stops.at(-1))
    there?.focus({ preventScroll: true })
  }, [w?.start]) // eslint-disable-line react-hooks/exhaustive-deps

  const id = 'sdui-h-' + view.id
  const title = tx(p.title)
  const waiting = view.state === 'deferred' || (page.busy(view.id) && !view.children.length)
  const rows = view.children.filter((c): c is ViewOf<'TimeRow'> => c.type === 'TimeRow')
  const rowOf = (e: { target: EventTarget | null }) => (e.target as Element | null)?.closest?.('[data-type="TimeRow"]')?.getAttribute('data-node') || null
  return (
    <section ref={box} {...drawn(view)} className="sdui-guide" data-shifts={p.shift ? '' : undefined} data-sdui-section={view.id} aria-busy={waiting || undefined}>
      {(title || (p.shift && w)) && (
        <div className="hub-head" data-sdui-head>
          <div className="sdui-head-text">{title && <h2 id={id}>{title}</h2>}</div>
          {p.shift && w && <Times w={w} now={now} go={go} inert={!!page.inert} />}
        </div>
      )}
      {state}
      {p.preview && rows.length > 0 && <Preview set={p.preview} rows={rows} tell={highlight} picture={picture} />}
      {(rows.length > 0 || waiting) && (
        <div role="grid" aria-label={view.label} data-nav-group className="sdui-guide-grid" data-compact={page.layout.breakpoint === 'compact' ? '' : undefined}
          id={'sdui-in-' + view.id} onFocus={(e) => { const row = rowOf(e); if (row) highlight.current(row) }} onBlur={(e) => { if (!e.currentTarget.contains(e.relatedTarget)) highlight.current(null) }}
          onPointerOver={(e: PointerEvent) => { if (e.pointerType === 'mouse') highlight.current(rowOf(e)) }} onPointerLeave={(e: PointerEvent) => { if (e.pointerType === 'mouse') highlight.current(null) }}>
          {w && <div className="sdui-guide-times" aria-hidden="true">{(p.ticks || []).map((k) => <span key={k.at} style={{ insetInlineStart: percent(across(k.at, w)), width: percent(1800 / (w.end - w.start)) }}>{k.label}</span>)}</div>}
          {waiting ? Array.from({ length: 6 }, (_, i) => <div key={i} className="sdui-guide-row sdui-ph" aria-hidden="true"><i className="skel" /></div>)
            : w && rows.map((r) => <Row key={r.id} view={r} w={w} now={now} picture={picture} />)}
          {w && !waiting && now >= w.start && now < w.end && <i className="sdui-guide-now" aria-hidden="true" style={{ '--at': across(now, w) } as CSSProperties} />}
        </div>
      )}
    </section>
  )
}

// Earlier, now, later, and another day: for a mouse and a finger, and for whoever would rather not walk there.
function Times({ w, now, go, inert }: { w: Window; now: number; go: (at: number | 'now') => void; inert: boolean }) {
  const page = usePage()
  const day = 86_400
  const name = new Intl.DateTimeFormat(page.device.locale || undefined, { weekday: 'short', day: 'numeric', month: 'short' })
  const dayOf = (at: number) => new Date(at * 1000).toDateString()
  const days = Array.from({ length: 9 }, (_, i) => i - 1).map((k) => ({ value: String(k), label: k === 0 ? t('Today') : name.format(new Date((now + k * day) * 1000)) }))
  const shown = days.find((d) => dayOf(now + Number(d.value) * day) === dayOf(w.start))?.value ?? ''
  return (
    <div className="sdui-guide-nav">
      <button type="button" className="btn sm" disabled={inert} onClick={() => go(shiftTo(w, 'earlier'))}>{t('Earlier')}</button>
      <button type="button" className="btn sm" disabled={inert} onClick={() => go('now')}>{t('Now')}</button>
      <button type="button" className="btn sm" disabled={inert} onClick={() => go(shiftTo(w, 'later'))}>{t('Later')}</button>
      <Select inputSize="sm" aria-label={t('Day')} value={shown} disabled={inert} options={shown ? days : [{ value: '', label: name.format(new Date(w.start * 1000)) }, ...days]}
        onChange={(e) => { if (e.target.value) go(e.target.value === '0' ? 'now' : w.start + (Number(e.target.value) - (shown ? Number(shown) : Math.round((w.start - now) / day))) * day) }} />
    </div>
  )
}

const Row = memo(function Row({ view, w, now, picture }: { view: ViewOf<'TimeRow'>; w: Window; now: number; picture: Draw }) {
  const p = view.node.props || {}
  return (
    <div {...drawn(view)} role="row" aria-label={view.label} className={'sdui-guide-row' + (p.dim ? ' dim' : '')}>
      <div role="rowheader" className="sdui-guide-channel">
        {p.number && <span className="sdui-guide-number">{p.number}</span>}
        {p.logo && <span className="sdui-guide-logo">{picture(p.logo, undefined, true)}</span>}
        <span className="sdui-guide-name" title={p.title}>{p.title}</span>
      </div>
      <div role="presentation" className="sdui-guide-lane">
        {view.children.map((c) => (c.type === 'TimeSlot' ? <Slot key={c.id} view={c} w={w} now={isOn(c.node.props || {}, now) ? now : 0} /> : null))}
      </div>
    </div>
  )
})

const HOLD_MS = 500

// now: the moment it is while the slot is on, else 0, so that the others aren't drawn again as time passes.
const Slot = memo(function Slot({ view, w, now }: { view: ViewOf<'TimeSlot'>; w: Window; now: number }) {
  const page = usePress()
  const p = view.node.props || {}
  const { action, focus } = view.node
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null)
  const hold = useRef<number | undefined>(undefined)
  const held = useRef(false)
  useEffect(() => () => window.clearTimeout(hold.current), [])
  const at = place(p, w)
  if (!at) return null
  const does = !page.inert && plan(action, { externalLinks: page.externalLinks }).do !== 'nothing'
  const more = !page.inert && p.actions?.length ? p.actions : null
  const act = () => { if (does) page.act(action, view) }
  const open = (el: HTMLElement, x?: number, y?: number) => {
    if (!more) return
    const r = el.getBoundingClientRect()
    held.current = true
    setMenu({ x: x || r.left + 8, y: y || r.bottom })
  }
  const stopHold = () => window.clearTimeout(hold.current)
  const keys = (e: KeyboardEvent<HTMLElement>) => {
    if (e.key !== 'Enter' && e.key !== ' ') return
    e.preventDefault()
    if (e.repeat) { if (!held.current) open(e.currentTarget); return }
    held.current = false
    // Holding Select offers what else can be done; without that, a press acts at once.
    if (!more) act()
  }
  return <>
    <div {...drawn(view)} {...focusOf(view.node)} role="gridcell" className="sdui-guide-slot" data-kind={p.kind === 'gap' ? 'gap' : now ? 'on' : undefined}
      data-start={p.start} data-end={p.end} data-tv-first={focus?.default || undefined}
      aria-label={slotLabel(p, !!now)} aria-haspopup={more ? 'menu' : undefined} aria-expanded={more ? !!menu : undefined}
      tabIndex={focus || does || more ? 0 : undefined} title={p.title} style={{ insetInlineStart: percent(at.at), width: percent(at.wide) }}
      onClick={() => { if (held.current) { held.current = false; return } act() }}
      onKeyDown={keys} onKeyUp={(e) => { if (more && (e.key === 'Enter' || e.key === ' ') && !held.current) { e.preventDefault(); act() } held.current = false }}
      onContextMenu={(e: MouseEvent<HTMLElement>) => { if (more) { e.preventDefault(); stopHold(); open(e.currentTarget, e.clientX, e.clientY); held.current = false } }}
      onPointerDown={(e) => { held.current = false; if (more && e.pointerType === 'touch') { const { currentTarget: el, clientX: x, clientY: y } = e; hold.current = window.setTimeout(() => open(el, x, y), HOLD_MS) } }}
      onPointerUp={stopHold} onPointerCancel={stopHold} onPointerLeave={stopHold}>
      <span className="sdui-guide-words">
        {view.text.title && <b data-part="title">{view.text.title}</b>}
        {view.text.subtitle && <span className="sdui-guide-sub" data-part="subtitle">{view.text.subtitle}</span>}
      </span>
      {!!p.flags?.length && <span className="sdui-guide-marks" aria-hidden="true">{p.flags.map((f) => MARKS[f] && <span key={f} data-flag={f}>{sduiIcon(MARKS[f])}</span>)}</span>}
      {now > 0 && <span className="progress" aria-hidden="true"><i style={{ width: percent(gone(p, now)) }} /></span>}
    </div>
    {menu && more && <ActionMenu label={p.title || t('Options')} x={menu.x} y={menu.y} onClose={() => setMenu(null)}
      entries={more.map((m) => ({ key: m.id, label: tx(m.label), action: m.action }))} act={(a) => page.act(a, view)} />}
  </>
})

// Above the grid: the highlighted row's picture and what is on it, at one height whatever is highlighted, so moving
// the highlight never moves the grid. Its live stream plays there once the highlight has settled, one at a time; what
// this browser can't play, and a person who asked for less motion, keep the picture.
function Preview({ set, rows, tell, picture }: { set: { mode: string; size: string; settleMs: number; sound?: boolean }; rows: ViewOf<'TimeRow'>[]; tell: { current: (row: string | null) => void }; picture: Draw }) {
  const page = usePage()
  const [on, setOn] = useState<{ row: string; inside: boolean } | null>(null)
  const [live, setLive] = useState('')
  tell.current = (row) => setOn((was) => (row ? (was?.row === row && was.inside ? was : { row, inside: true }) : was && { ...was, inside: false }))
  const shown = rows.find((r) => r.id === on?.row) || rows[0]
  const p: ChannelPreview = shown.node.props?.preview || { title: shown.node.props?.title || '' }
  const stream = page.inert || page.reducedMotion || p.slate ? null : serverStream(p.live)
  const inside = !!on?.inside
  const keep = set.mode === 'last'
  useEffect(() => {
    if (!on || !stream || (!inside && !keep)) { setLive(''); return }
    if (!inside) return // the last one goes on
    setLive('')
    const id = window.setTimeout(() => setLive(stream), Math.max(0, set.settleMs))
    return () => window.clearTimeout(id)
  }, [on?.row, stream, inside, keep, set.settleMs]) // eslint-disable-line react-hooks/exhaustive-deps
  const Live = slot('livePreview')
  return (
    <div className="sdui-guide-preview" data-size={set.size} data-nav-skip>
      <div className="sdui-guide-screen">
        {p.slate ? <span className="sdui-guide-slate">{p.slateText || t('Back soon')}</span> : picture(p.picture, p.title)}
        {live && live === stream && Live && <Live key={live} url={live} muted={!set.sound} title={p.title} />}
      </div>
      <div className="sdui-guide-about"><b>{p.title}</b>{p.text && <p>{p.text}</p>}</div>
    </div>
  )
}
