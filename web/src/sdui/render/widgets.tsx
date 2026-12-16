// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState, type CSSProperties, type ReactNode } from 'react'
import { useMedia } from '../../shell/useNav'
import { useApp } from '../../state'
import { profileName } from '../../api'
import { sduiIcon } from './icons'
import { drawn } from './context'
import type { View, ViewOf } from '../model'
import { date, t } from '../../i18n'

// WidgetGrid and Widget (docs/SDUI.md): a grid of tiles, each in its own cell by x, y, w and h, as the Dashboard look draws
// it. A phone has two columns at most, and a tile wider than that takes the full width; anywhere else a tile keeps its
// cell. What a tile shows depends on its kind: a clock needs no data, a server's status is a line per figure, and the
// kinds that list titles hold their cards.

const int = (v: number | undefined, d: number, lo: number, hi: number) => (v === undefined ? d : Math.min(hi, Math.max(lo, Math.trunc(v))))

// What each kind of tile is called by its picture.
const KIND_ICON: Record<string, string> = { continue: 'play', liveNow: 'live', recordings: 'record', stats: 'chart', serverStatus: 'devices', clock: 'clock' }
// Whole sentences, so a language can put the name where it goes.
const greeting = (h: number, who: string) => (who
  ? (h < 5 ? t('Good night, {name}', { name: who }) : h < 12 ? t('Good morning, {name}', { name: who }) : h < 18 ? t('Good afternoon, {name}', { name: who }) : t('Good evening, {name}', { name: who }))
  : (h < 5 ? t('Good night') : h < 12 ? t('Good morning') : h < 18 ? t('Good afternoon') : t('Good evening')))

export function WidgetGridView({ view, draw }: { view: ViewOf<'WidgetGrid'>; draw: (child: View) => ReactNode }) {
  const phone = useMedia('(max-width: 700px)')
  const tiles = view.children.filter((c): c is ViewOf<'Widget'> => c.type === 'Widget')
  const asked = int(view.node.props?.columns, 4, 1, 12)
  const columns = phone ? Math.min(2, asked) : asked
  // Rows with nothing in them take no room: the rows tiles ask for are counted off in order (a tile hidden for this
  // profile, or one with nothing to show, leaves no gap).
  const rows = [...new Set(tiles.map((c) => int(c.node.props?.y, 0, 0, 40)))].sort((a, b) => a - b)
  const { user } = useApp()
  const who = user ? profileName(user) : ''
  return (
    <>
    <p className="sdui-greet">{greeting(new Date().getHours(), who)}</p>
    <div {...drawn(view)} className="sdui-widgets" role="group" aria-label={view.label} style={{ gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))`, '--widget-cols': columns } as CSSProperties} data-sdui-section={view.id} data-columns={asked}>
      {tiles.map((c) => <WidgetCell key={c.id} view={c} columns={columns} phone={phone} draw={draw} rows={rows} />)}
    </div>
    </>
  )
}

function WidgetCell({ view, columns, phone, draw, rows }: { view: ViewOf<'Widget'>; columns: number; phone: boolean; draw: (child: View) => ReactNode; rows: number[] }) {
  const { kind = 'continue', ...p } = view.node.props || {}
  const w = Math.min(columns, int(p.w, 1, 1, 12))
  const h = int(p.h, 1, 1, 8)
  // Placed by its column and row, clamped so it stays inside the grid. A phone has no room for columns of its own: its
  // tiles take the order they have and a width of one column, or the whole row when they are wider than one.
  const x = Math.min(int(p.x, 0, 0, 11), columns - w)
  const y = int(p.y, 0, 0, 40)
  const place: CSSProperties = phone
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
