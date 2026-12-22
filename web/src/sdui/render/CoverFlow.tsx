// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The cover flow (NativeView "coverFlow"): the covers the server sent in the sections inside, in a row with one in
// front and the others turned away either side. A swipe, a press on a side cover or the arrow keys bring another to
// the front; pressing the one in front does what its card does (opens the album or the book). Only the few nearest are
// on the page, and it is moved by transforms alone, so a weak machine copes with a long library.
import { useEffect, useRef, useState, type CSSProperties } from 'react'
import { t } from '../../i18n'
import { IconLeft, IconRight } from '../../icons'
import { Placeholder } from '../../ui/Placeholder'
import { media } from '../host'
import type { View, ViewOf } from '../model'
import { usePage } from './context'

const REACH = 3

/** The first section inside that holds cards. */
export function coverSection(view: View): View | undefined {
  if (view.children.some((c) => c.type === 'Card')) return view
  for (const c of view.children) { const hit = coverSection(c); if (hit) return hit }
  return undefined
}

export function CoverFlow({ section }: { section: View }) {
  const page = usePage()
  const covers = section.children.filter((c): c is ViewOf<'Card'> => c.type === 'Card')
  const [chosen, setAt] = useState(0)
  const at = Math.max(0, Math.min(covers.length - 1, chosen))
  const start = useRef<{ x: number; y: number } | null>(null)
  const dragged = useRef(false)
  const box = useRef<HTMLDivElement | null>(null)
  const front = useRef<HTMLButtonElement | null>(null)
  const refocus = useRef(false)
  useEffect(() => { if (refocus.current) { refocus.current = false; front.current?.focus({ preventScroll: true }) } }, [at])
  // The next page of covers, before the last one is reached.
  const near = section.hasMore && at >= covers.length - REACH - 2 && !page.busy(section.id) && !page.failed(section.id)
  useEffect(() => { if (near) page.more(section.id) }, [near, section.id]) // eslint-disable-line react-hooks/exhaustive-deps
  if (!covers.length) return null
  const go = (i: number, focus?: boolean) => {
    const n = Math.max(0, Math.min(covers.length - 1, i))
    if (focus && n !== at) refocus.current = true
    setAt(n)
  }
  // Books stand tall; records are square.
  const tall = covers.some((c) => c.node.props?.kind === 'audiobook' || c.node.props?.kind === 'book' || c.node.props?.shape === 'poster')
  const now = covers[at]
  return (
    <div ref={box} className={'sdui-cf' + (tall ? ' tall' : '')} role="group" aria-roledescription={t('carousel')} aria-label={t('Covers')}
      onPointerDown={(e) => { start.current = { x: e.clientX, y: e.clientY }; dragged.current = false }}
      onPointerCancel={() => { start.current = null }}
      onPointerUp={(e) => {
        const s = start.current
        start.current = null
        if (!s) return
        const rtl = getComputedStyle(e.currentTarget).direction === 'rtl'
        const dx = (e.clientX - s.x) * (rtl ? -1 : 1)
        if (Math.abs(dx) > 36 && Math.abs(dx) > Math.abs(e.clientY - s.y)) { dragged.current = true; go(at + (dx < 0 ? 1 : -1)) }
      }}
      onKeyDown={(e) => {
        const rtl = getComputedStyle(e.currentTarget).direction === 'rtl'
        const step = e.key === 'ArrowLeft' ? (rtl ? 1 : -1) : e.key === 'ArrowRight' ? (rtl ? -1 : 1) : 0
        const to = step ? at + step : e.key === 'Home' ? 0 : e.key === 'End' ? covers.length - 1 : e.key === 'PageUp' ? at - REACH * 2 : e.key === 'PageDown' ? at + REACH * 2 : null
        // At either end the key is left to whatever moves focus about the page.
        if (to === null || to < 0 && at === 0 || to >= covers.length && at === covers.length - 1) return
        e.preventDefault(); e.stopPropagation(); go(to, true)
      }}>
      <div className="sdui-cf-row">
        {covers.slice(Math.max(0, at - REACH), at + REACH + 1).map((c) => {
          const i = covers.indexOf(c), d = i - at
          const url = c.node.props?.image?.url
          return (
            <button key={c.id} type="button" ref={d === 0 ? front : undefined} className={'sdui-cf-cover' + (d === 0 ? ' front' : '')}
              style={{ '--d': d, '--a': Math.abs(d), zIndex: REACH + 1 - Math.abs(d) } as CSSProperties}
              tabIndex={d === 0 ? 0 : -1} aria-hidden={d === 0 ? undefined : true} aria-label={d === 0 ? c.label : undefined}
              data-tv-first={d === 0 || undefined}
              onClick={() => { if (dragged.current) return; if (d !== 0) go(i, true); else if (!page.inert) void page.act(c.node.action, c) }}>
              <span className="sdui-cf-art">{url?.startsWith('/api/') ? <img src={media(url)} alt="" draggable={false} decoding="async" /> : <Placeholder title={c.node.props?.title || ''} />}</span>
            </button>
          )
        })}
      </div>
      {covers.length > 1 && <>
        <button type="button" className="sdui-cf-step prev" disabled={at === 0} onClick={() => go(at - 1)} aria-label={t('Previous cover')}><IconLeft /></button>
        <button type="button" className="sdui-cf-step next" disabled={at === covers.length - 1} onClick={() => go(at + 1)} aria-label={t('Next cover')}><IconRight /></button>
      </>}
      <div className="sdui-cf-name" aria-live="polite"><b><bdi>{now.node.props?.title}</bdi></b>{now.node.props?.subtitle && <span><bdi>{now.node.props.subtitle}</bdi></span>}</div>
    </div>
  )
}
