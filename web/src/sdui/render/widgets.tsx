// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState, type CSSProperties, type ReactNode } from 'react'
import { useMedia } from '../../ui/useMedia'
import { sduiIcon } from './icons'
import { drawn } from './context'
import type { View, ViewOf } from '../model'
import { date } from '../../i18n'

// WidgetGrid and Widget (docs/SDUI.md): a grid of tiles, each in its own cell by x, y, w and h, as the Dashboard look draws
// it. A phone has two columns at most, and a tile wider than that takes the full width; anywhere else a tile keeps its
// cell. What a tile shows depends on its kind: a clock needs no data, a server's status is a line per figure, and the
// kinds that list titles hold their cards.

const int = (v: number | undefined, d: number, lo: number, hi: number) => (v === undefined ? d : Math.min(hi, Math.max(lo, Math.trunc(v))))

// What each kind of tile is called by its picture.
const KIND_ICON: Record<string, string> = { continue: 'play', stats: 'chart', serverStatus: 'devices', clock: 'clock' }

export function WidgetGridView({ view, draw }: { view: ViewOf<'WidgetGrid'>; draw: (child: View) => ReactNode }) {
  const phone = useMedia('(max-width: 700px)')
  const tiles = view.children.filter((c): c is ViewOf<'Widget'> => c.type === 'Widget')
  const asked = int(view.node.props?.columns, 4, 1, 12)
  const columns = phone ? Math.min(2, asked) : asked
  const flow = view.node.props?.flow === true
  // Rows with nothing in them take no room: the rows tiles ask for are counted off in order (a tile hidden for this
  // profile, or one with nothing to show, leaves no gap).
  const rows = [...new Set(tiles.map((c) => int(c.node.props?.y, 0, 0, 40)))].sort((a, b) => a - b)
  // The same for columns: those left of every tile, when the ones placed there are hidden, are no hole at the start.
  const left = Math.min(...tiles.map((c) => int(c.node.props?.x, 0, 0, 11)))
  return (
    <>
    <div {...drawn(view)} className={'sdui-widgets' + (flow ? ' flow' : '')} role="group" aria-label={view.label} style={flow ? undefined : { gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))`, '--widget-cols': columns } as CSSProperties} data-sdui-section={view.id} data-columns={asked}>
      {tiles.map((c) => <WidgetCell key={c.id} view={c} columns={columns} phone={phone} draw={draw} rows={rows} left={left} flow={flow} />)}
    </div>
    </>
  )
}

function WidgetCell({ view, columns, phone, draw, rows, left, flow }: { view: ViewOf<'Widget'>; columns: number; phone: boolean; draw: (child: View) => ReactNode; rows: number[]; left: number; flow: boolean }) {
  const { kind = 'continue', ...p } = view.node.props || {}
  const w = Math.min(columns, int(p.w, 1, 1, 12))
  const h = int(p.h, 1, 1, 8)
  // Placed by its column and row, clamped so it stays inside the grid. A phone has no room for columns of its own: its
  // tiles take the order they have and a width of one column, or the whole row when they are wider than one.
  const x = Math.min(int(p.x, 0, 0, 11) - left, columns - w)
  const y = int(p.y, 0, 0, 40)
  // In a grid that flows, a row's cells share all of it by their widths: flex gives each w/used of what its row leaves.
  // (Half a pixel short, so that rounding never sends a row's last cell to the next.)
  const place: CSSProperties = flow ? { flex: `${w} ${w} calc(${(w * 100) / columns}% - var(--flow-gap) * ${1 - w / columns} - .5px)` } : phone
    ? { gridColumn: w >= 2 ? '1 / -1' : 'auto', gridRow: `span ${h}`, order: y * 12 + x }
    : { gridColumn: `${x + 1} / span ${w}`, gridRow: `${Math.max(0, rows.indexOf(y)) + 1} / span ${h}` }
  const title = view.text.title
  return (
    <section {...drawn(view)} className={'sdui-widget elev-1 kind-' + kind} style={place} role="region" aria-label={view.label} data-kind={kind} data-w={p.w} data-h={h} data-nav-group>
      {title && <h3 className="sdui-widget-title"><span className="sdui-widget-ic" aria-hidden="true">{sduiIcon(KIND_ICON[kind])}</span><span data-part="title">{title}</span></h3>}
      <div className="sdui-widget-body">
        {kind === 'clock' ? <LiveClock /> : view.children.map((c) => <div key={c.id} className="sdui-widget-item">{draw(c)}</div>)}
      </div>
    </section>
  )
}

// The clock: the time and the date in the device's own format, needing no data; it moves on at each minute, and a
// screen reader gets the time once, not every second.
function LiveClock() {
  const [now, setNow] = useState(() => new Date())
  useEffect(() => {
    let t: ReturnType<typeof setTimeout>
    const tick = () => { setNow(new Date()); t = setTimeout(tick, 60000 - (Date.now() % 60000) + 50) }
    t = setTimeout(tick, 60000 - (Date.now() % 60000) + 50)
    return () => clearTimeout(t)
  }, [])
  return (
    <p className="sdui-clock">
      <time className="sdui-clock-time" dateTime={now.toISOString()}>{date(now, { hour: 'numeric', minute: '2-digit' })}</time>
      <span className="sdui-clock-date">{date(now, { weekday: 'long' })}</span>
    </p>
  )
}
