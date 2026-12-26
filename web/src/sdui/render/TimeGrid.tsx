// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A TimeGrid: a schedule of rows (channels, rooms), each holding what is on when, under a header of times and a line at
// now, with the highlighted row's picture above it, playing live and muted once the highlight settles. Its rules are in
// ../timeGrid.ts; how focus moves over it, in ../focus.ts. What plays in the preview is the app's (slot livePreview).

import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent, type MouseEvent, type PointerEvent, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { useSearchParams } from 'react-router-dom'
import { IconCalendar, IconLeft, IconMore, IconMute, IconRight, IconVolume } from '../../icons'
import { usePlayerHostActions, usePlayerRunning } from '../../app/player/PlayerHost'
import { useSession } from '../../app/session'
import { t, tx, date, sameDay, useRegion } from '../../i18n'
import { Select } from '../../ui/Field'
import { useInput } from '../../ui/useInput'
import { frameCode, loadedCode, type Pkg } from '../frame/code'
import { moveCorner, setCorner, useCornerPlace } from '../frame/corner'
import { useThemeJson } from '../frame/useThemeJson'
import { lookVars, previewLeft, previewWide, secondLine, type DrawnLook } from '../guideLook'
import { slot } from '../host'
import type { ViewOf } from '../model'
import { plan, serverStream } from '../routes'
import type { Action, ChannelPreview, GuideLook, Node, GuidePreview, Picture as PictureRef } from '../screens'
import { slotLabel } from '../model'
import { across, isOn, MARKS, place, samePage, shiftAction, shiftTo, sliverEnd, windowOf, type Window } from '../timeGrid'
import { ActionMenu } from './CardMenu'
import { drawn, focusOf, usePage, usePress } from './context'
import { sduiIcon } from './icons'
import '../guide.css'
import '../guide-looks.css'
import { GuideLooks } from '../../app/tv/GuideLooks'
import { guideShown, keepTvLook } from '../../app/tvLook'
import { clock as clockText } from '../../i18n/formats'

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

// The look a guide is drawn in, from witty-screens: null until its code is here, and the guide is then drawn in the
// app's own colours (sdui.css).
function useLook(look: GuideLook | undefined): { drawn: DrawnLook | null; ground: boolean } {
  const [pkg, setPkg] = useState<Pkg | null>(loadedCode)
  const theme = useThemeJson(true)
  useEffect(() => {
    if (pkg) return
    let on = true
    frameCode.load().then((p) => { if (on) setPkg(p) }, () => { /* the frame says so, and offers another try */ })
    return () => { on = false }
  }, [pkg])
  const key = JSON.stringify(look || {})
  return useMemo(() => {
    if (!pkg) return { drawn: null, ground: false }
    try {
      const drawn = JSON.parse(pkg.guideLook(key, theme)) as DrawnLook
      const own = (JSON.parse(theme) as { colors: Record<string, string> }).colors.bg || ''
      // A look with colours of its own brings its own ground.
      return { drawn, ground: drawn.tones.background.slice(0, 7).toLowerCase() !== own.slice(0, 7).toLowerCase() }
    } catch (e) { console.warn('The guide\'s look:', e); return { drawn: null, ground: false } }
  }, [pkg, key, theme])
}

const moreContrast = () => matchMedia('(prefers-contrast: more)').matches

export function TimeGridView({ view, state, picture }: { view: ViewOf<'TimeGrid'>; state: ReactNode; picture: Draw }) {
  const page = usePage()
  const p = view.node.props || {}
  const w = windowOf(p)
  const now = useNow(p)
  // The Look panel (?look=1): what is moved over is drawn at once, over the person's own settings.
  const [query, setQuery] = useSearchParams()
  const choosing = !page.inert && query.has('look')
  const [trying, setTrying] = useState<string | null>(null)
  const worn = useMemo(() => (trying ? ({ ...p.look, name: trying, shape: undefined, colors: undefined, typeface: undefined } as GuideLook) : p.look), [p.look, trying])
  useEffect(() => setTrying(null), [p.look?.name])
  const { drawn: look, ground } = useLook(worn)
  // The pages of Live TV beside the guide wear its theme too.
  useEffect(() => { if (!page.inert) keepTvLook(worn?.name ?? '') }, [worn?.name, page.inert])
  useEffect(() => (page.inert ? undefined : guideShown()), [page.inert])
  const compact = page.layout.breakpoint === 'compact'
  const second = secondLine(look?.shape, worn)
  const vars = useMemo(() => (look ? lookVars(look, worn, page.tv ? 2 : compact ? 0 : 1, moreContrast()) : undefined), [look, worn, page.tv, compact])
  const box = useRef<HTMLElement | null>(null)
  const highlight = useRef<(row: string | null, slot?: string) => void>(() => {})
  // Where focus goes once the grid has moved on in time: the row it was on, and the time it was going to.
  const after = useRef<{ row: string; at: number } | null>(null)

  const go = (at: number | 'now') => {
    if (page.inert || !p.shift) return
    // Now is at the ruler's start: what was scrolled sideways comes back to it.
    if (at === 'now') box.current?.querySelector('.sdui-guide-body')?.scrollTo({ left: 0 })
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

  useClearRuler(box, now, w?.start, view.children.length)
  const id = 'sdui-h-' + view.id
  // Twelve hours or twenty-four, as the server wrote the ruler's times.
  const twelve = /[ap]\.?m/i.test(p.ticks?.[0]?.label || '')
  const written = useRegion()
  const clock = useMemo(() => ({ format: (d: Date | number) => clockText(d, { hour: twelve ? 'numeric' : '2-digit' }, { ...written, hour12: twelve }) }), [written, twelve])
  const title = tx(p.title)
  const waiting = view.state === 'deferred' || (page.busy(view.id) && !view.children.length)
  const rows = view.children.filter((c): c is ViewOf<'TimeRow'> => c.type === 'TimeRow')
  // Off a television the grid is one Tab stop with the arrows moving inside it; a remote moves by itself (tv.ts).
  const grid = useRef<HTMLDivElement | null>(null)
  const stopAt = useRef<HTMLElement | null>(null)
  useLayoutEffect(() => { if (!page.tv && grid.current) oneStop(grid.current, stopAt) })
  // The row the highlight is on, or was last on, is marked on the page itself: drawing the grid again for it would cost
  // every move of the highlight.
  const mark = (row: string | null, slot = '') => {
    highlight.current(row, slot)
    if (!row) return
    box.current?.querySelector('[data-type="TimeRow"][data-current]')?.removeAttribute('data-current')
    box.current?.querySelector(`[data-node="${CSS.escape(row)}"]`)?.setAttribute('data-current', '')
  }
  // The row and slot the highlight was last on: what the guide's keys and its Record button are about.
  const lit = useRef<{ row: string; slot: string }>({ row: '', slot: '' })
  const keep = (e: { target: EventTarget | null }) => {
    const el = e.target as Element | null
    const row = el?.closest?.('[data-type="TimeRow"]')?.getAttribute('data-node')
    if (row) lit.current = { row, slot: el?.closest('[data-type="TimeSlot"]')?.getAttribute('data-node') || '' }
  }
  const act = useGuideKeys(box, lit, view, rows)
  // A guide that can be moved in time is a page of its own: it fills the window and scrolls inside.
  const whole = !!(p.shift && w) && !page.inert
  useFill(box, whole, view.children.length)
  const shrink = useStrip(box, whole)
  const remote = useInput().kind === 'remote'
  const rowOf = (e: { target: EventTarget | null }) => (e.target as Element | null)?.closest?.('[data-type="TimeRow"]')?.getAttribute('data-node') || null
  const slotOf = (e: { target: EventTarget | null }) => (e.target as Element | null)?.closest?.('[data-type="TimeSlot"]')?.getAttribute('data-node') || ''
  return (
    <section ref={box} {...drawn(view)} className="sdui-guide" style={{ ...vars, '--g-halves': w ? Math.max(1, Math.round((w.end - w.start) / 1800)) : 4 } as CSSProperties} data-lines={second ? '2' : undefined} data-narrow={compact ? '' : undefined} data-look={look?.shape.name} data-edges={look?.shape.edges} data-capitals={look?.shape.capitals ? '' : undefined}
      data-row-highlight={look?.shape.rowHighlight ? '' : undefined} data-focus={look?.shape.focus} data-progress={look?.shape.progress} data-accent={look?.shape.accentWords ? '' : undefined} data-number-blocks={look?.shape.numberBlocks ? '' : undefined}
      data-double-rule={look?.shape.doubleRule ? '' : undefined} data-flat={look?.shape.flat ? '' : undefined} data-plate={look?.shape.plate ? '' : undefined} data-split={look?.shape.split && !compact ? '' : undefined} data-shifts={p.shift ? '' : undefined} data-whole={whole ? '' : undefined} data-remote={remote ? '' : undefined} data-sdui-section={view.id} aria-busy={waiting || undefined}>
      {title && (
        <div className={'hub-head' + (p.shift && w ? ' sr-only' : '')} data-sdui-head>
          <div className="sdui-head-text"><h2 id={id}>{title}</h2></div>
        </div>
      )}
      {state}
      <div className="sdui-guide-body" data-ground={ground ? '' : undefined}>
      {p.preview && rows.length > 0 && (p.preview.corner ? <CornerPreview set={p.preview} rows={rows} tell={highlight} />
        : <Preview set={p.preview} rows={rows} tell={highlight} picture={picture} look={look} chosen={worn} compact={compact} />)}
      {(rows.length > 0 || waiting) && (
        <div className="sdui-guide-sheet">
          <div className="sdui-guide-all">
          {w && <div className="sdui-guide-head">
            {p.shift && <Tools w={w} now={now} go={go} inert={!!page.inert} box={box} act={act} preview={!!p.preview && !p.preview.corner && !compact} narrow={compact} />}
            <div className="sdui-guide-times" aria-hidden="true"><div className="sdui-guide-lanes">{(p.ticks || []).map((k) => <span key={k.at} style={{ insetInlineStart: percent(across(k.at, w)), width: percent(1800 / (w.end - w.start)) }}>{k.label}</span>)}</div></div>
            {!waiting && now >= w.start && now < w.end && worn?.nowLine !== false && <i className="sdui-guide-now" aria-hidden="true" data-edge={across(now, w) < (compact ? 0.16 : 0.04) ? '' : undefined} style={{ '--at': across(now, w) } as CSSProperties}><b>{clock.format(new Date(now * 1000))}</b></i>}
          </div>}
          <div ref={grid} onKeyDown={page.tv ? undefined : (e) => moveInGrid(e, stopAt)} role="grid" aria-label={view.label} data-nav-group className="sdui-guide-grid" data-compact={compact ? '' : undefined}
            id={'sdui-in-' + view.id} onFocus={(e) => { const row = rowOf(e); if (row) { mark(row, slotOf(e)); keep(e); if (e.target.matches(':focus-visible')) shrink(rows.findIndex((r) => r.id === row)) } }} onBlur={(e) => { if (!e.currentTarget.contains(e.relatedTarget)) { mark(null); if (e.relatedTarget) barBack(false) } }}
            onPointerOver={(e: PointerEvent) => { if (e.pointerType === 'mouse') mark(rowOf(e), slotOf(e)) }} onPointerLeave={(e: PointerEvent) => { if (e.pointerType === 'mouse') mark(null) }}>
            {waiting ? Array.from({ length: 6 }, (_, i) => <div key={i} className="sdui-guide-row sdui-ph" aria-hidden="true"><i className="skel" /></div>)
              : w && rows.map((r, i) => <Row key={r.id} view={r} w={w} now={now} picture={picture} striped={!!look?.shape.stripes && i % 2 === 1} logos={worn?.logos !== false} progress={worn?.progress !== false} nowLine={worn?.nowLine !== false} second={second} narrow={compact} />)}
          </div>
          </div>
        </div>
      )}
      </div>
      {choosing && <GuideLooks module={view.node.scope ?? ''} current={p.look?.name ?? ''} onTry={setTrying}
        onClose={(kept) => { setTrying(kept); setQuery((q) => { q.delete('look'); return q }, { replace: true }) }} />}
    </section>
  )
}

// The guide is as high as what the window has left under it and over the music bar or a phone's tabs, so its rows
// scroll inside it and the page never does.
// Its picture may grow into what few rows leave under them (--guide-spare, guide.css); data-roomy when that is a lot.
function useFill(box: { current: HTMLElement | null }, on: boolean, rows: number) {
  useLayoutEffect(() => {
    const el = box.current
    if (!el || !on) return
    let frame = 0
    const fit = () => {
      const sheet = el.querySelector<HTMLElement>('.sdui-guide-sheet')
      const down = sheet?.scrollTop ?? 0, side = sheet?.scrollLeft ?? 0
      // Measured while too tall, when what follows the guide on the page is all there is under it.
      el.style.blockSize = window.innerHeight + 'px'
      const r = el.getBoundingClientRect()
      const at = r.top + window.scrollY
      let room = window.innerHeight - at - Math.max(0, document.documentElement.scrollHeight - (r.bottom + window.scrollY))
      // What is held over the page's foot.
      document.querySelectorAll('.mu-bar, .tabbar').forEach((bar) => {
        const b = bar.getBoundingClientRect()
        if (b.height && b.top > window.innerHeight / 2) room = Math.min(room, b.top - at - 8)
      })
      // Too little for a picture and rows both (a phone on its side with music on): the rows have it.
      el.toggleAttribute('data-tight', room < 240)
      el.style.blockSize = Math.max(150, Math.floor(room)) + 'px'
      const top = el.querySelector<HTMLElement>('.sdui-guide-preview'), all = el.querySelector<HTMLElement>('.sdui-guide-all')
      // Few channels: the rows grow first, up to twice their height, and the picture has what is left after that. Not where
      // the picture stands beside them (data-split), which a television's never does.
      el.style.setProperty('--guide-spare', '0px')
      el.style.removeProperty('--guide-grow')
      el.removeAttribute('data-tall-rows')
      if (sheet && all && all.offsetHeight && !el.hasAttribute('aria-busy') && !(el.hasAttribute('data-split') && !document.documentElement.classList.contains('tv-mode'))) {
        const extra = el.getBoundingClientRect().bottom - sheet.getBoundingClientRect().top - all.offsetHeight - 16
        const grow = Math.min(2, Math.max(1, 1 + extra / all.offsetHeight))
        if (grow > 1.02) el.style.setProperty('--guide-grow', String(Math.floor(grow * 100) / 100))
        // The description has as many lines (two at most) as the grown row has room for, whole.
        const row = all.querySelector<HTMLElement>('.sdui-guide-row'), line = all.querySelector<HTMLElement>('.sdui-guide-words > b')
        const size = line ? parseFloat(getComputedStyle(line).fontSize) : 0
        const lines = row && size ? Math.min(2, Math.floor((row.offsetHeight - size * 3.2) / (size * 1.15))) : 0
        if (grow >= 1.3 && lines > 0) el.setAttribute('data-tall-rows', String(lines))
      }
      // The sheet's own height follows the preview's, so what is left is reckoned from the rows.
      const spare = top && sheet && all && !el.hasAttribute('aria-busy')
        ? Math.max(0, Math.floor(el.getBoundingClientRect().bottom - top.getBoundingClientRect().top - (sheet.getBoundingClientRect().top - top.getBoundingClientRect().bottom) - all.offsetHeight - 16)) : 0
      el.style.setProperty('--guide-spare', spare + 'px')
      el.toggleAttribute('data-roomy', spare >= 360)
      if (sheet) { sheet.scrollTop = down; sheet.scrollLeft = side }
    }
    const soon = () => { cancelAnimationFrame(frame); frame = requestAnimationFrame(fit) }
    fit()
    window.addEventListener('resize', soon)
    const seen = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(soon)
    seen?.observe(document.body)
    const page = el.closest('.sdui')
    if (page) seen?.observe(page)
    const all = el.querySelector('.sdui-guide-all')
    if (all) seen?.observe(all)
    return () => { cancelAnimationFrame(frame); seen?.disconnect(); window.removeEventListener('resize', soon); el.style.blockSize = ''; el.style.removeProperty('--guide-spare'); el.style.removeProperty('--guide-grow'); el.removeAttribute('data-tall-rows'); el.removeAttribute('data-tight'); el.removeAttribute('data-roomy') }
  }, [box, on, rows])
}

// On a television the bar over the page is away while the highlight is down the guide, for two more channels.
const FULL = 'data-guide-full'
function barBack(away: boolean) {
  const root = document.documentElement
  if (root.hasAttribute(FULL) === away) return
  root.toggleAttribute(FULL, away)
  window.dispatchEvent(new Event('resize'))
}

// While the highlight moves down a long list the top is a strip (data-strip, guide.css), which gives the rows its room;
// it comes back when the highlight rests.
function useStrip(box: { current: HTMLElement | null }, on: boolean): (row: number) => void {
  const was = useRef(0)
  const rest = useRef<number | undefined>(undefined)
  useEffect(() => () => window.clearTimeout(rest.current), [])
  useEffect(() => {
    if (!on) return
    // Back brings the bar back first, and only then does what Back does.
    const back = (e: globalThis.KeyboardEvent) => {
      if (!['Escape', 'Backspace', 'GoBack', 'BrowserBack'].includes(e.key) || !document.documentElement.hasAttribute(FULL)) return
      if ((e.target as Element | null)?.closest?.('input, textarea, [role="dialog"], [role="menu"]')) return
      e.preventDefault()
      e.stopPropagation()
      barBack(false)
      box.current?.querySelector<HTMLElement>('.sdui-guide-row [data-sdui-focus], .sdui-guide-row .sdui-guide-slot')?.focus()
    }
    window.addEventListener('keydown', back, true)
    return () => { window.removeEventListener('keydown', back, true); barBack(false) }
  }, [box, on])
  return (row) => {
    const el = box.current
    if (on && row > 0 && document.documentElement.classList.contains('tv-mode')) barBack(true)
    const down = row > was.current
    was.current = row
    if (!on || !el || el.hasAttribute('data-roomy') || row < 2 || (!down && !el.hasAttribute('data-strip'))) return
    el.setAttribute('data-strip', '')
    window.clearTimeout(rest.current)
    rest.current = window.setTimeout(() => {
      el.removeAttribute('data-strip')
      requestAnimationFrame(() => { if (el.contains(document.activeElement)) document.activeElement?.scrollIntoView({ block: 'nearest', inline: 'nearest' }) })
    }, 1500)
  }
}

// The time at now stands on the ruler: a ruler's time it would cover isn't drawn.
function useClearRuler(box: { current: HTMLElement | null }, now: number, start: number | undefined, rows: number) {
  useLayoutEffect(() => {
    const el = box.current
    if (!el) return
    const clear = () => {
      const at = el.querySelector('.sdui-guide-now b')?.getBoundingClientRect()
      const words = document.createRange()
      el.querySelectorAll<HTMLElement>('.sdui-guide-lanes > span').forEach((tick) => {
        words.selectNodeContents(tick)
        const r = words.getBoundingClientRect()
        tick.style.visibility = at && at.width && r.left < at.right + 4 && r.right > at.left - 4 ? 'hidden' : ''
      })
    }
    clear()
    if (typeof ResizeObserver === 'undefined') return
    const seen = new ResizeObserver(clear)
    seen.observe(el)
    return () => seen.disconnect()
  }, [box, now, start, rows])
}

// A remote's keys and a keyboard's, by the names a page's TimeGrid and TimeRows use.
const GUIDE_KEYS: Record<string, string> = {
  ColorF0Red: 'red', ColorF1Green: 'green', ColorF2Yellow: 'yellow', ColorF3Blue: 'blue', Info: 'info', i: 'info',
  MediaPlayPause: 'play', MediaPlay: 'play', k: 'play', MediaRecord: 'red',
}

const nodeById = (n: Node, id: string): Node | undefined => {
  if (n.id === id) return n
  for (const c of n.children || []) { const hit = nodeById(c, id); if (hit) return hit }
  return undefined
}

// What the page says the keys do (TimeGrid keys, TimeRow play), about the highlighted slot or row; and the dock's
// buttons that are about it too, which are given the same item.
function useGuideKeys(box: { current: HTMLElement | null }, lit: { current: { row: string; slot: string } }, view: ViewOf<'TimeGrid'>, rows: ViewOf<'TimeRow'>[]): (a: Action) => void {
  const run = useRef<(a: Action) => void>(() => {})
  const page = usePage()
  const now = useRef({ page, view, rows })
  now.current = { page, view, rows }
  useEffect(() => {
    const about = () => {
      const row = now.current.rows.find((r) => r.id === lit.current.row) || now.current.rows[0]
      const slots = (row?.children.filter((c) => c.type === 'TimeSlot') || []) as ViewOf<'TimeSlot'>[]
      const slot = slots.find((c) => c.id === lit.current.slot) || slots.find((c) => c.node.props?.progress !== undefined)
      return { row, slot, rowItem: row?.node.props?.itemId || '', item: slot?.node.props?.itemId || row?.node.props?.itemId || '' }
    }
    const filled = (a: Action): Action => {
      const { rowItem, item } = about()
      if (a.type === 'navigate') return { ...a, to: (a.to || '').replace('{item}', encodeURIComponent(item)).replace('{row}', encodeURIComponent(rowItem)) }
      return !a.item && item ? { ...a, item, params: { row: rowItem, ...a.params } } : a
    }
    const key = (e: globalThis.KeyboardEvent) => {
      const name = GUIDE_KEYS[e.key]
      const at = e.target as Element | null
      // Letters are typed where something takes them, and the player has its own keys.
      if (!name || e.repeat || e.ctrlKey || e.metaKey || e.altKey || at?.closest('input, textarea, select, [contenteditable], [role="dialog"], video')) return
      const { view, page } = now.current
      if (page.inert) return
      const said = view.node.props?.keys?.find((k) => k.key === name)
      let a: Action | undefined = said?.action
      if (!a && name === 'play') {
        // What is on now plays; else what the row says the Play key does.
        const { row } = about()
        const on = row?.children.find((c) => c.type === 'TimeSlot' && c.node.props?.progress !== undefined)
        a = on?.node.action?.type === 'play' ? on.node.action : row?.node.props?.play
      }
      if (!a) return
      e.preventDefault()
      e.stopPropagation()
      page.act(filled(a), view)
    }
    run.current = (a) => { const { page, view } = now.current; page.act(a.type === 'command' && !a.op?.includes(':guide.') ? a : filled(a), view) }
    const press = (e: Event) => {
      const id = (e.target as Element | null)?.closest?.('.sdui-dock [data-node], [data-sheet] [data-node]')?.getAttribute('data-node')
      if (!id) return
      const button = nodeById(now.current.page.doc.root, id)
      const a = button?.action
      if (!a || a.type !== 'command' || a.item || !a.op?.includes(':guide.')) return
      e.preventDefault()
      e.stopPropagation()
      now.current.page.act(filled(a), now.current.view)
    }
    document.addEventListener('keydown', key)
    document.addEventListener('click', press, true)
    return () => { document.removeEventListener('keydown', key); document.removeEventListener('click', press, true) }
  }, [box, lit])
  return useRef((a: Action) => run.current(a)).current
}

// The buttons of the page's bar, as the menu beside the ruler offers them.
function barButtons(root: Node, inBar = false): { key: string; label: string; action: Action }[] {
  const label = (root.props as { label?: string } | undefined)?.label
  const own = inBar && root.action && label ? [{ key: root.id, label: tx(label), action: root.action }] : []
  return own.concat((root.children || []).flatMap((c) => barButtons(c, inBar || root.type === 'Dock')))
}

// Earlier, now, later, another day, and the menu: on the ruler's own row, for a mouse, a finger and a remote.
function Tools({ w, now, go, inert, box, act, preview, narrow }: { w: Window; now: number; go: (at: number | 'now') => void; inert: boolean; box: { current: HTMLElement | null }; act: (a: Action) => void; preview: boolean; narrow: boolean }) {
  const page = usePage()
  const [menu, setMenu] = useState<{ x: number; y: number; entries: { key: string; label: string; action: Action }[] } | null>(null)
  const day = 86_400
  // Short enough for the tools' column: nine days never hold two with the same weekday and date.
  const name = { format: (d: Date | number) => date(d, { weekday: 'short', day: 'numeric' }) }
  const dayOf = (at: number) => new Date(at * 1000).toDateString()
  const days = Array.from({ length: 9 }, (_, i) => i - 1).map((k) => ({ value: String(k), label: k === 0 ? t('Today') : name.format(new Date((now + k * day) * 1000)) }))
  const shown = days.find((d) => dayOf(now + Number(d.value) * day) === dayOf(w.start))?.value ?? ''
  // Entries of the guide's own, told apart from the page's by their op.
  const own = (key: string, label: string): { key: string; label: string; action: Action } => ({ key, label, action: { type: 'command', op: 'guide-menu:' + key } })
  const open = (el: HTMLElement) => {
    const r = el.getBoundingClientRect()
    const customise = document.querySelector('[data-customise]')
    setMenu({ x: r.left, y: r.bottom + 4, entries: [
      ...(narrow ? [own('earlier', t('Earlier')), own('now', t('Now')), own('later', t('Later'))] : []),
      ...barButtons(page.doc.root),
      ...(preview ? [own('smaller', t('Smaller preview')), own('larger', t('Larger preview'))] : []),
      ...(customise ? [own('customise', (customise.textContent || customise.getAttribute('aria-label') || '').trim() || t('Customize this page'))] : []),
    ] })
  }
  const run = (a?: Action) => {
    if (!a) return
    if (a.type !== 'command' || !a.op?.startsWith('guide-menu:')) return act(a)
    const what = a.op.slice('guide-menu:'.length)
    if (what === 'now') go('now')
    else if (what === 'earlier' || what === 'later') go(shiftTo(w, what))
    else if (what === 'customise') document.querySelector<HTMLElement>('[data-customise]')?.click()
    else box.current?.dispatchEvent(new CustomEvent('sdui-guide-size', { detail: what === 'larger' ? 1.2 : 1 / 1.2 }))
  }
  return (
    <div className="sdui-guide-nav">
      {!narrow && <button type="button" className="ibtn sdui-guide-earlier" aria-label={t('Earlier')} title={t('Earlier')} disabled={inert} onClick={() => go(shiftTo(w, 'earlier'))}><IconLeft /></button>}
      {!narrow && <button type="button" className="btn sm" disabled={inert} onClick={() => go('now')}>{t('Now')}</button>}
      {!narrow && <button type="button" className="ibtn sdui-guide-later" aria-label={t('Later')} title={t('Later')} disabled={inert} onClick={() => go(shiftTo(w, 'later'))}><IconRight /></button>}
      {/* Today is an icon; another day is named, as the ruler says times only. The list is the device's own. */}
      <span className="sdui-guide-day" data-today={shown === '0' ? '' : undefined}>
        <IconCalendar />
        <Select inputSize="sm" aria-label={t('Day')} title={t('Day')} value={shown} disabled={inert} options={shown ? days : [{ value: '', label: name.format(new Date(w.start * 1000)) }, ...days]}
          onChange={(e) => { if (e.target.value) go(e.target.value === '0' ? 'now' : w.start + (Number(e.target.value) - (shown ? Number(shown) : Math.round((w.start - now) / day))) * day) }} />
      </span>
      <button type="button" className="ibtn sdui-guide-more" aria-label={t('More')} title={t('More')} aria-haspopup="menu" aria-expanded={!!menu} disabled={inert} onClick={(e) => open(e.currentTarget)}><IconMore /></button>
      {menu && <ActionMenu label={t('More')} x={menu.x} y={menu.y} onClose={() => setMenu(null)} entries={menu.entries} act={run} />}
    </div>
  )
}

type Second = 'details' | 'subtitle' | null

// A hover label only where the title isn't readable in full.
const tip = (on: HTMLElement, words: HTMLElement | null, title: string | undefined) => {
  on.title = words && (words.scrollWidth > words.clientWidth || words.scrollHeight > words.clientHeight + 1) ? title || '' : ''
}

const Row = memo(function Row({ view, w, now, picture, striped, logos, progress, nowLine, second, narrow }: { view: ViewOf<'TimeRow'>; w: Window; now: number; picture: Draw; striped: boolean; logos: boolean; progress: boolean; nowLine: boolean; second: Second; narrow: boolean }) {
  const p = view.node.props || {}
  const page = usePress()
  const play = page.inert ? undefined : p.play
  const cut = narrow ? sliverEnd(view.children.map((c) => (c.type === 'TimeSlot' ? c.node.props || {} : {})), w) : null
  return (
    <div {...drawn(view)} role="row" aria-label={view.label} className={'sdui-guide-row' + (p.dim ? ' dim' : '')} data-striped={striped ? '' : undefined}>
      <div role="rowheader" className="sdui-guide-channel" data-plays={play ? '' : undefined} onClick={play ? () => page.act(play, view) : undefined}>
        {play && <button type="button" className="sdui-guide-watch" aria-label={t('Watch {channel}', { channel: p.title || p.number || '' })} />}
        {p.number && <span className="sdui-guide-number">{p.number}</span>}
        {logos && <span className="sdui-guide-logo">{p.logo && picture(p.logo, undefined, true)}<i className="sdui-guide-mono" aria-hidden="true">{monogram(p.title, p.number)}</i></span>}
        <span className="sdui-guide-name" dir="auto" onPointerEnter={(e) => tip(e.currentTarget, e.currentTarget, p.title)}>{p.title}</span>
      </div>
      <div role="presentation" className="sdui-guide-lane">
        {view.children.map((c) => (c.type === 'TimeSlot' && !(cut && (c.node.props?.end ?? 0) === cut) ? <Slot key={c.id} from={cut && c.node.props?.start === cut ? w.start : undefined} view={c} w={w} now={isOn(c.node.props || {}, now) ? now : 0} past={(c.node.props?.end ?? 0) <= now} progress={progress} nowLine={nowLine} second={second} /> : null))}
      </div>
    </div>
  )
})

// What the arrows move between: a row's way to watch its channel, then its programmes.
const STOPS = '.sdui-guide-watch, .sdui-guide-slot[tabindex]'
type Stop = { current: HTMLElement | null }

function oneStop(grid: HTMLElement, at: Stop) {
  const all = [...grid.querySelectorAll<HTMLElement>(STOPS)]
  if (!at.current || !all.includes(at.current)) at.current = all.find((c) => c.dataset.kind === 'on') ?? all[0] ?? null
  for (const c of all) c.tabIndex = c === at.current ? 0 : -1
}

function moveInGrid(e: KeyboardEvent<HTMLElement>, at: Stop) {
  if (!e.key.startsWith('Arrow') || e.altKey || e.ctrlKey || e.metaKey) return
  const from = (e.target as HTMLElement).closest<HTMLElement>(STOPS)
  const row = from?.closest('[role=row]')
  if (!from || !row) return
  const inRow = (r: Element) => [...r.querySelectorAll<HTMLElement>(STOPS)]
  let to: HTMLElement | undefined
  if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
    const forward = (e.key === 'ArrowRight') !== (getComputedStyle(from).direction === 'rtl')
    const all = inRow(row)
    to = all[all.indexOf(from) + (forward ? 1 : -1)]
  } else {
    const rows = [...e.currentTarget.querySelectorAll('[role=row]')].filter((r) => inRow(r).length)
    const next = rows[rows.indexOf(row) + (e.key === 'ArrowDown' ? 1 : -1)]
    if (next) {
      const all = inRow(next)
      const start = Number(from.dataset.start)
      // The programme on at the time this one begins; from a channel, its channel.
      to = from.dataset.start ? [...all].reverse().find((c) => c.dataset.start && Number(c.dataset.start) <= start) ?? all.find((c) => c.dataset.start) : all[0]
    }
  }
  e.preventDefault()
  if (!to) return
  at.current = to
  for (const c of e.currentTarget.querySelectorAll<HTMLElement>(STOPS)) c.tabIndex = c === to ? 0 : -1
  to.focus()
}

// Two letters of a channel's name, or one of a short name and its number's.
function monogram(title: string | undefined, number: string | undefined): string {
  const words = (title || '').split(/[^\p{L}\p{N}]+/u).filter(Boolean)
  const first = (s: string | undefined) => (s ? Array.from(s)[0] : '')
  const letters = words.length > 1 ? first(words[0]) + first(words[1]) : Array.from(words[0] || '').slice(0, 2).join('')
  return letters.toLocaleUpperCase() || number || ''
}

const HOLD_MS = 500

// now: the moment it is while the slot is on, else 0, so that the others aren't drawn again as time passes.
const Slot = memo(function Slot({ view, w, now, past, progress, nowLine, second, from }: { view: ViewOf<'TimeSlot'>; w: Window; now: number; past: boolean; progress: boolean; nowLine: boolean; second: Second; from?: number }) {
  const page = usePress()
  const p = view.node.props || {}
  const { action, focus } = view.node
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null)
  const hold = useRef<number | undefined>(undefined)
  const held = useRef(false)
  useEffect(() => () => window.clearTimeout(hold.current), [])
  const at = place(from === undefined ? p : { ...p, start: from }, w)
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
  const about = cellAbout((p as { description?: string }).description, view.text.title, view.text.subtitle, view.text.details)
  return <>
    <div {...drawn(view)} {...focusOf(view.node)} role="gridcell" className="sdui-guide-slot" data-kind={p.kind === 'gap' ? 'gap' : now ? 'on' : past ? 'past' : undefined}
      data-start={p.start} data-end={p.end} data-tv-first={focus?.default || undefined}
      aria-label={slotLabel(p, !!now)} aria-haspopup={more ? 'menu' : undefined} aria-expanded={more ? !!menu : undefined}
      tabIndex={focus || does || more ? 0 : undefined} onPointerEnter={(e) => tip(e.currentTarget, e.currentTarget.querySelector<HTMLElement>('[data-part="title"]'), p.title)} style={{ insetInlineStart: percent(at.at), width: percent(at.wide) }}
      onClick={() => { if (held.current) { held.current = false; return } act() }}
      onKeyDown={keys} onKeyUp={(e) => { if (more && (e.key === 'Enter' || e.key === ' ') && !held.current) { e.preventDefault(); act() } held.current = false }}
      onContextMenu={(e: MouseEvent<HTMLElement>) => { if (more) { e.preventDefault(); stopHold(); open(e.currentTarget, e.clientX, e.clientY); held.current = false } }}
      onPointerDown={(e) => { held.current = false; if (more && e.pointerType === 'touch') { const { currentTarget: el, clientX: x, clientY: y } = e; hold.current = window.setTimeout(() => open(el, x, y), HOLD_MS) } }}
      onPointerUp={stopHold} onPointerCancel={stopHold} onPointerLeave={stopHold}>
      {/* The line at the current time, inside the cell and before its words, so it passes under them. */}
      {now > 0 && nowLine && at.wide > 0 && <i className="sdui-guide-nowmark" aria-hidden="true" style={{ insetInlineStart: percent((across(now, w) - at.at) / at.wide) }} />}
      <span className="sdui-guide-words">
        {view.text.title && <b data-part="title" dir="auto">{view.text.title}</b>}
        {/* What this look doesn't show is there still, for what reads the page. */}
        {view.text.subtitle && <span className="sdui-guide-sub" data-part="subtitle" dir="auto" hidden={second !== 'subtitle'}>{view.text.subtitle}</span>}
        {second === 'details' ? (p.time || view.text.details) && <span className="sdui-guide-sub" dir="auto">{p.time && <span className="sdui-guide-when" data-alone={view.text.details ? undefined : ''}><bdi>{p.time}</bdi>{view.text.details ? ' · ' : ''}</span>}{view.text.details && <bdi data-part="details">{view.text.details}</bdi>}</span>
          : view.text.details && <span data-part="details" hidden>{view.text.details}</span>}
        {/* Shown where the rows are tall (few channels); the cell's label says it already. */}
        {about && <span className="sdui-guide-desc" aria-hidden="true" dir="auto">{about}</span>}
      </span>
      {!!p.flags?.length && <span className="sdui-guide-marks" aria-hidden="true">{p.flags.map((f) => MARKS[f] && <span key={f} data-flag={f}>{sduiIcon(MARKS[f])}</span>)}</span>}
      {/* Drawn over the part of the cell in view, so it ends exactly on the line at now. */}
      {now > 0 && progress && at.wide > 0 && <span className="progress" aria-hidden="true"><i style={{ width: percent(Math.max(0, across(now, w) - at.at) / at.wide) }} /></span>}
    </div>
    {menu && more && <ActionMenu label={p.title || t('Options')} x={menu.x} y={menu.y} onClose={() => setMenu(null)}
      entries={more.map((m) => ({ key: m.id, label: tx(m.label), action: m.action }))} act={(a) => page.act(a, view)} />}
  </>
})

// What a tall cell says under its title and second line: the description alone. A description may begin by saying the
// year and kind again ("1979 · Comedy. …"), which are said above; one that is nothing else is left out.
function cellAbout(description?: string, ...said: (string | undefined)[]): string {
  const rest = (description ?? '').replace(/^\s*(?:(?:19|20)\d\d(?:\s*[,·]\s*[^.]*)?\.\s*)+/, '').trim()
  return said.some((s) => s && (s === rest || s === `${rest}.`)) ? '' : rest
}

type SlotWords = { title?: string; time?: string; subtitle?: string; description?: string; rating?: string; kind?: string; progress?: number }

const streamName = (url: string | null) => (url || '').replace(/([?&])ticket=[^&]*/, '$1')

// The words are the highlighted row's; unless the guide is set to follow it, the picture is one channel's and stays on
// it, so pointing at or focusing another channel changes only the text. The first row's stream starts once the guide has stood a moment, one at a time. What
// this browser can't play, and a person who asked for less motion, keep the picture.
function useLive(set: GuidePreview, rows: ViewOf<'TimeRow'>[], tell: { current: (row: string | null, slot?: string) => void }) {
  const page = usePage()
  const [on, setOn] = useState<{ row: string; slot: string } | null>(null)
  const [tuned, setTuned] = useState('')
  const [live, setLive] = useState('')
  tell.current = (row, slot = '') => { if (row) setOn((was) => (was?.row === row && was.slot === slot ? was : { row, slot })) }
  const shown = rows.find((r) => r.id === on?.row) || rows[0]
  // description and rating: the server sends them; ../screens (generated from the SDK) does not name them yet.
  const p: ChannelPreview & { description?: string; rating?: string } = shown.node.props?.preview || { title: shown.node.props?.title || '' }
  // The channel in the picture: the one first tuned, while the guide still has its row.
  // A guide set to follow the highlight plays the row pointed at instead, the one before it stopped first.
  const playing = set.mode === 'highlight' ? shown : rows.find((r) => r.id === tuned) || rows[0]
  const its = playing.node.props?.preview as ChannelPreview | undefined
  const stream = page.inert || page.reducedMotion || its?.slate ? null : serverStream(its?.live)
  const what = streamName(stream)
  useEffect(() => {
    if (!stream) { setLive(''); return }
    setLive('')
    const id = window.setTimeout(() => { setTuned(playing.id); setLive(stream) }, Math.max(0, set.settleMs))
    return () => window.clearTimeout(id)
  }, [playing.id, what, set.settleMs]) // eslint-disable-line react-hooks/exhaustive-deps
  // A programme other than what is on, highlighted: the words are its own. The picture and the stream stay the channel's.
  const lit = shown.children.find((c): c is ViewOf<'TimeSlot'> => c.type === 'TimeSlot' && c.id === on?.slot)?.node.props as SlotWords | undefined
  const words = lit && lit.progress === undefined && lit.kind !== 'gap' ? { ...p, title: lit.title || '', time: lit.time, text: lit.subtitle, description: lit.description, rating: lit.rating, next: undefined } : p
  const cur = shown.children.find((c): c is ViewOf<'TimeSlot'> => c.type === 'TimeSlot' && (words === p ? c.node.props?.progress !== undefined : c.id === on?.slot))
  return { shown, playing, cur, p: words, live: live && streamName(live) === what ? live : '', stop: () => setLive('') }
}

// What the channel's guide knows of the programme beyond the grid's own words: its description, year, genre, cast and
// when it is on again. Asked of the route beside the channel's stream once the highlight has settled; a channel that
// has no such route, or a title this person may not see, adds nothing.
type More = { programme?: { desc?: string; description?: string; year?: number; genre?: string }; credits?: { cast?: { name: string }[] } | null; schedule?: { start: number; this?: boolean }[] }
const useHttp = () => { try { return useSession().http } catch { return null } } // drawn with no session: nothing to ask
function useMore(live: string | undefined, start: number | undefined): More | null {
  const http = useHttp()
  const at = live && start ? /^\/api\/v2(\/modules\/.+)\/live\.m3u8/.exec(live)?.[1] : undefined
  const path = at ? `${at}/programme?start=${Math.floor(start!) + 1}` : ''
  const [got, setGot] = useState<{ path: string; more: More } | null>(null)
  useEffect(() => {
    if (!path || !http) return
    let gone = false
    const id = window.setTimeout(() => { http.json<More>('GET', path).then((more) => { if (!gone) setGot({ path, more }) }, () => {}) }, 600)
    return () => { gone = true; window.clearTimeout(id) }
  }, [path, http])
  return got?.path === path ? got.more : null
}

// How wide this device's person made the preview, over what the page says: in points.
const WIDTH = 'witty.guidePreview'
const keptWidth = () => { try { return Number(localStorage.getItem(WIDTH)) || 0 } catch { return 0 } }

// Whether the preview is heard. Opening a guide makes no sound unless the person asked for it: their press of the
// button is kept on this device, until the setting behind it says something new.
const SOUND = 'witty.guideSound.'
const useWho = () => { try { return useSession().me?.id ?? 0 } catch { return 0 } } // drawn with no session: nobody's own
function useSound(asked: boolean): [boolean, () => void] {
  const key = SOUND + useWho()
  const [kept, setKept] = useState<{ on: boolean; over: boolean } | null>(() => { try { return JSON.parse(localStorage.getItem(key) || 'null') } catch { return null } })
  const on = kept && kept.over === asked ? kept.on : asked
  return [on, () => {
    const next = { on: !on, over: asked }
    setKept(next)
    try { localStorage.setItem(key, JSON.stringify(next)) } catch { /* only until the page is left */ }
  }]
}

// The button says in words which it is.
// While the app's own player is running, the preview shows no stream and that player has the sound: no button.
function SoundButton({ on, press }: { on: boolean; press: () => void }) {
  if (usePlayerRunning()) return null
  return <button type="button" className="sdui-guide-sound" aria-pressed={on} onClick={press} onPointerDown={(e) => e.stopPropagation()}>{on ? <IconVolume /> : <IconMute />}<span>{on ? t('Sound on') : t('Sound off')}</span></button>
}

// Above the grid: the highlighted row's picture and what is on it, at one height whatever is highlighted, so moving
// the highlight never moves the grid.
function Preview({ set, rows, tell, picture, look, chosen, compact }: { set: GuidePreview; rows: ViewOf<'TimeRow'>[]; tell: { current: (row: string | null, slot?: string) => void }; picture: Draw; look: DrawnLook | null; chosen?: GuideLook; compact: boolean }) {
  const page = usePage()
  const { shown, playing, cur, p, live } = useLive(set, rows, tell)
  const press = usePress()
  const [sound, turnSound] = useSound(!!set.sound)
  const [width, setWidth] = useState(keptWidth)
  const screen = useRef<HTMLDivElement | null>(null)
  // The box is also where the app's own player goes while it runs on this page (PlayerHost).
  const { place } = usePlayerHostActions()
  const box = useCallback((el: HTMLDivElement | null) => { screen.current = el; place(el) }, [place])
  const whole = useRef<HTMLDivElement | null>(null)
  const Live = slot('livePreview')
  const shape = look?.shape
  const resize = (by: number) => {
    const next = Math.round(Math.max(180, (screen.current?.offsetWidth || 0) / page.pt * by))
    setWidth(next)
    try { localStorage.setItem(WIDTH, String(next)) } catch { /* only until the page is left */ }
  }
  const resizing = useRef(resize)
  resizing.current = resize
  useEffect(() => {
    const section = whole.current?.closest('.sdui-guide')
    const size = (e: Event) => resizing.current((e as CustomEvent<number>).detail)
    section?.addEventListener('sdui-guide-size', size)
    return () => section?.removeEventListener('sdui-guide-size', size)
  }, [])
  const row = shown.node.props || {}
  const wide = previewWide(shape, { width: width || set.width }, compact)
  const channel = <p className="sdui-guide-of">{row.number && <span className="sdui-guide-number">{row.number}</span>}<span dir="auto">{row.title}</span>{p.time && <span className="sdui-guide-at" dir="auto">{p.time}</span>}</p>
  // Year and kind, how long, age rating and what is next share a line, so the words take little of the guide's room.
  // The description may start by saying the year and kind again: said once, on that line.
  const said = /^(\d{4}(?:(?: ·|,) .*?)?)\.(?:\s+|$)/.exec(p.description || '')
  const slot_ = cur?.node.props
  const more = useMore(compact || page.inert ? undefined : p.live ?? (shown.node.props?.preview as ChannelPreview | undefined)?.live, slot_?.kind === 'gap' ? undefined : slot_?.start)
  const about = cellAbout(p.description) || cellAbout(more?.programme?.description) || cellAbout(more?.programme?.desc)
  const cast = more?.credits?.cast?.slice(0, 5).map((c) => c.name).join(', ')
  const again = (more?.schedule ?? []).filter((x) => !x.this && x.start > (slot_?.start ?? 0)).slice(0, 3)
    // The day is named only where it isn't today.
    .map((x) => { const d = new Date(x.start * 1000); return clockText(d, sameDay(d, new Date()) ? {} : { weekday: 'short' }) }).join(', ')
  const known = [more?.programme?.year || '', more?.programme?.genre || ''].filter(Boolean).join(', ')
  const long = slot_?.kind !== 'gap' && slot_?.start && slot_.end ? t('{count} min', { count: Math.round((slot_.end - slot_.start) / 60) }) : ''
  const facts = [said ? said[1] : cur?.text.details || known, long, p.rating].filter(Boolean).join(' · ')
  const next = /^(\d{1,2}[:.]\d{2}(?:\s?[AP]M)?) (.+)$/i.exec(p.next || '')
  const then = next ? t('Next, {time}: {title}', { time: next[1], title: next[2] }) : p.next
  // A channel with no picture of what is on sends its logo: that stays in the box, and isn't washed across the band.
  const bare = (url: string | undefined) => (url || '').replace(/[?&]w=\d+/, '')
  const art = shape?.art && chosen?.art !== false && p.picture && bare(p.picture.url) !== bare(row.logo?.url)
  return (
    <div ref={whole} className="sdui-guide-preview" data-side={previewLeft(shape, chosen) ? 'left' : 'right'} data-compact={compact ? '' : undefined} data-own={(width || set.width) && !compact ? '' : undefined} data-nav-skip style={{ '--g-wide': wide } as CSSProperties}>
      {art && <div className="sdui-guide-art" aria-hidden="true">{picture(p.picture)}</div>}
      <div className="sdui-guide-box">
        <div className="sdui-guide-screen" ref={box}>
          {p.slate ? <span className="sdui-guide-slate">{p.slateText || t('Back soon')}</span> : picture(p.picture, p.title)}
          {live && Live && <Live key={live} url={live} muted={!sound} title={p.title} />}
        </div>
        {/* A press on the picture watches the channel, full screen. */}
        {!page.inert && playing.node.props?.play && <button type="button" className="sdui-guide-watch" aria-label={t('Watch {title}', { title: playing.node.props.title || '' })} onClick={() => press.act(playing.node.props?.play, playing)} />}
        {!page.inert && <SoundButton on={sound} press={turnSound} />}
      </div>
      {!compact && shape?.clock === 'big' && <Clock side={shape.clockSide || 'start'} figures={shape.clockStyle || 'type'} />}
      <div className="sdui-guide-side">
      {!compact && <div className="sdui-guide-line">{channel}</div>}
      <div className="sdui-guide-about">
        {compact && channel}
        <b dir="auto">{p.title}</b>
        {/* A phone's words have no grid cell beside them to say how far along it is. */}
        {compact && slot_?.progress !== undefined && slot_.start && slot_.end && <span className="progress" aria-hidden="true"><i style={{ width: Math.min(100, Math.max(0, ((Date.now() / 1000 - slot_.start) / (slot_.end - slot_.start)) * 100)) + '%' }} /></span>}
        {p.text && <p className="sdui-guide-text" dir="auto">{p.text}</p>}
        {about && <p className="sdui-guide-text sdui-guide-told" dir="auto" tabIndex={0}>{about}</p>}
        {(facts || then) && <p className="sdui-guide-small sdui-guide-facts">{facts && <span dir="auto">{facts}</span>}{then && <span dir="auto">{then}</span>}</p>}
        {cast && <p className="sdui-guide-text sdui-guide-cast" dir="auto">{t('Cast: {names}', { names: cast })}</p>}
        {again && <p className="sdui-guide-small" dir="auto">{t('On again: {times}', { times: again })}</p>}
      </div>
      </div>
    </div>
  )
}

// The time and the date beside the preview, in a look that has them there. It reads the device's clock.
function Clock({ side, figures }: { side: string; figures: string }) {
  const [now, set] = useState(() => new Date())
  useEffect(() => {
    const look = () => { if (!document.hidden) set(new Date()) }
    const id = window.setInterval(look, 10_000)
    document.addEventListener('visibilitychange', look)
    return () => { window.clearInterval(id); document.removeEventListener('visibilitychange', look) }
  }, [])
  return (
    <p className="sdui-guide-clock" data-side={side} data-figures={figures} aria-hidden="true">
      <b>{clockText(now)}</b>
      <span>{date(now, { weekday: 'long', day: 'numeric', month: 'long' })}</span>
    </p>
  )
}

// A guide that has the whole page: the stream plays in the corner of the app's frame, which says where that is and has
// its name, Expand (what a press on the channel does) and Close.
function CornerPreview({ set, rows, tell }: { set: GuidePreview; rows: ViewOf<'TimeRow'>[]; tell: { current: (row: string | null, slot?: string) => void } }) {
  const page = usePage()
  const { playing: shown, live, stop } = useLive(set, rows, tell)
  const title = shown.node.props?.title || ''
  const place = useCornerPlace()
  const [sound, turnSound] = useSound(!!set.sound)
  const Live = slot('livePreview')
  // While the app's own player runs, it is the corner: no second frame.
  const running = usePlayerRunning()
  const label = [shown.node.props?.number, shown.node.props?.title].filter(Boolean).join(' ')
  const on = shown.children.find((c): c is ViewOf<'TimeSlot'> => c.type === 'TimeSlot' && c.node.props?.progress !== undefined)
  const to = (on?.node.action?.type === 'navigate' && on.node.action.to) || page.doc.page.route || ''
  const stopRef = useRef(stop)
  stopRef.current = stop
  // Where a finger or a mouse holding the picture was last.
  const held = useRef<{ x: number; y: number } | null>(null)
  const there = !!live && !!Live && !running
  useEffect(() => {
    if (!there) return
    setCorner({ label, to, stop: () => stopRef.current() })
    return () => setCorner(null)
  }, [there, label, to])
  if (!there || !place || !Live) return null
  return createPortal(<div className="sdui-guide-corner" style={{ left: place.view.x, top: place.view.y, width: place.view.w, height: place.view.h, cursor: 'move', touchAction: 'none' }}
    onPointerDown={(e) => { if (e.button !== 0) return; e.preventDefault(); e.currentTarget.setPointerCapture(e.pointerId); held.current = { x: e.clientX, y: e.clientY } }}
    onPointerMove={(e) => { const from = held.current; if (!from) return; held.current = { x: e.clientX, y: e.clientY }; moveCorner(e.clientX - from.x, e.clientY - from.y) }}
    onPointerUp={() => { held.current = null }} onPointerCancel={() => { held.current = null }} onLostPointerCapture={() => { held.current = null }}><Live key={live} url={live} muted={!sound} title={title} /><SoundButton on={sound} press={turnSound} /></div>, document.body)
}
