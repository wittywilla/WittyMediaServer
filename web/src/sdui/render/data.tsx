// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The components of a server-driven page that show facts as they are: a code to type, the time left, a log,
// how far something is, and a table. components.tsx draws them; a LogView draws its lines and a Table its rows.

import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { copyText } from '../../app/screens/files'
import { QrCode } from '../../components/QrCode'
import { t, tx } from '../../i18n'
import { IconDown } from '../../icons'
import { toast } from '../../ui/Toast'
import { origin } from '../host'
import { clock, type View, type ViewOf } from '../model'
import { drawn, usePage, usePress, stop } from './context'
import '../data.css'

export function CodeView({ view }: { view: ViewOf<'Code'> }) {
  const { text = '', link, isRoute, copyable, covered } = view.node.props || {}
  const [open, setOpen] = useState(false)
  if (!text) return null
  const hidden = !!covered && !open
  const address = link && isRoute ? origin().replace(/\/+$/, '') + link : link
  const copy = async () => {
    if (await copyText(text)) toast(t('Copied'))
    else { setOpen(true); toast(t('Copy it by hand')) }
  }
  return (
    <div {...drawn(view)} className="sdui-code" role="group" aria-label={view.text.label || t('Code')} data-sdui-section={view.id}>
      {view.text.label && <p className="muted" data-part="label">{view.text.label}</p>}
      <code className={text.length <= 16 && !text.includes('\n') ? 'short' : undefined} dir="ltr" data-part="text" aria-hidden={hidden || undefined}>{hidden ? '••••••' : text}</code>
      {(covered || copyable) && (
        <div className="sdui-code-buttons">
          {covered && <button type="button" className="btn sm" onClick={() => setOpen((o) => !o)}>{open ? t('Hide') : t('Show')}</button>}
          {copyable && <button type="button" className="btn sm" onClick={() => void copy()}>{t('Copy')}</button>}
        </div>
      )}
      {address && !hidden && <div className="sdui-code-qr"><QrCode text={address} label={t('QR code: {what}', { what: view.text.label || address })} /></div>}
    </div>
  )
}

export function CountdownView({ view }: { view: ViewOf<'Countdown'> }) {
  const page = usePage()
  const { seconds, until, expired } = view.node.props || {}
  const [left, setLeft] = useState<number | null>(null)
  const ran = useRef(false)
  const run = useRef(() => {})
  run.current = () => { if (!page.inert && expired) void page.act(expired, view) }
  useEffect(() => {
    // A moment, or so many seconds from when the page came.
    const end = until !== undefined && until !== '' ? Number(until) * 1000 : seconds !== undefined ? Date.now() + seconds * 1000 : NaN
    ran.current = false
    if (!Number.isFinite(end)) { setLeft(null); return }
    let timer: ReturnType<typeof setInterval> | undefined
    const tick = () => {
      const now = Math.max(0, Math.ceil((end - Date.now()) / 1000))
      setLeft(now)
      if (now > 0) return
      clearInterval(timer)
      if (!ran.current) { ran.current = true; run.current() }
    }
    timer = setInterval(tick, 1000)
    tick()
    return () => clearInterval(timer)
  }, [seconds, until])
  if (left === null) return null
  return (
    <p {...drawn(view)} className="sdui-countdown" data-sdui-section={view.id}>
      {view.text.label && <span className="muted" data-part="label">{view.text.label}</span>}
      <time dateTime={`PT${left}S`} aria-live="off" data-part="time">{clock(left)}</time>
    </p>
  )
}

export function ProgressView({ view, state, actions }: { view: ViewOf<'Progress'>; state: ReactNode; actions: ReactNode }) {
  const { value, max, tone, card, actions: buttons } = view.node.props || {}
  if (view.state) return <div {...drawn(view)} data-sdui-section={view.id}>{state}</div>
  const { label, phase, text } = view.text
  return (
    // With buttons it is a stop of the page, for a remote's arrows.
    <div {...(card && buttons?.length ? stop(view) : {})} {...drawn(view)} className={'sdui-progress' + (card ? ' card-own' : '')} data-tone={tone} data-sdui-section={view.id}>
      {(label || text) && <div className="sdui-progress-head"><span data-part="label">{label}</span><span data-part="text">{text}</span></div>}
      {/* With no value the bar is indeterminate. */}
      <progress value={value} max={max || 1} aria-label={view.label || undefined} />
      {phase && <p className="muted" data-part="phase">{phase}</p>}
      {card && !!buttons?.length && actions}
    </div>
  )
}

export function LogBox({ view, state }: { view: ViewOf<'LogView'>; state: ReactNode }) {
  const { follow, rows, keep } = view.node.props || {}
  const all = view.children.filter((c): c is ViewOf<'LogLine'> => c.type === 'LogLine')
  const lines = keep && keep > 0 ? all.slice(-keep) : all
  const box = useRef<HTMLDivElement | null>(null)
  const atEnd = useRef(true)
  const last = lines[lines.length - 1]?.id
  // Stays at the newest line until the person scrolls up.
  useLayoutEffect(() => {
    const el = box.current
    if (el && follow !== false && atEnd.current) el.scrollTop = el.scrollHeight
  }, [last, lines.length, follow])
  const title = view.text.title
  return (
    <section {...drawn(view)} className="sdui-log" data-sdui-section={view.id}>
      {title && <h2 data-part="title">{title}</h2>}
      {state}
      {!view.state && !lines.length && <p className="muted" data-part="empty">{view.text.empty || t('Nothing here yet.')}</p>}
      {lines.length > 0 && (
        <div ref={box} className="sdui-log-box" role="log" aria-label={view.label || t('Logs')} tabIndex={0} dir="ltr"
          style={rows ? { ['--log-rows' as string]: rows } : undefined}
          onScroll={(e) => { const el = e.currentTarget; atEnd.current = el.scrollHeight - el.scrollTop - el.clientHeight < 8 }}>
          <ol>
            {lines.map((l) => {
              const at = l.node.props?.at
              return (
                <li key={l.id} {...drawn(l)} data-tone={l.node.props?.tone}>
                  {l.text.time && <time dateTime={at !== undefined ? new Date(at * 1000).toISOString() : undefined} data-part="time">{l.text.time}</time>}
                  {l.text.from && <b data-part="from">{l.text.from}</b>}
                  <span data-part="text" dir="auto">{l.text.text}</span>
                </li>
              )
            })}
          </ol>
        </div>
      )}
    </section>
  )
}

// A file's place on the server takes lines: its name stands for it, and pressing shows the whole place.
const PLACE = /^(\/|[A-Za-z]:\\|\\\\)[^\n]*[\/\\][^\/\\\n]+$/
function Place({ path }: { path: string }) {
  const [whole, setWhole] = useState(false)
  const name = path.slice(Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\')) + 1)
  return <button type="button" className="sdui-place" aria-expanded={whole} title={whole ? undefined : path} onClick={() => setWhole((x) => !x)}><bdi>{whole ? path : name}</bdi></button>
}

export function TableView({ view, state, next, actions }: { view: ViewOf<'Table'>; state: ReactNode; next: ReactNode; actions: (row: ViewOf<'TableRow'>) => ReactNode }) {
  const press = usePress()
  const { columns = [], total } = view.node.props || {}
  const rows = view.children.filter((c): c is ViewOf<'TableRow'> => c.type === 'TableRow')
  const acting = rows.some((r) => r.node.props?.actions?.length)
  const wrap = useRef<HTMLDivElement | null>(null)
  const [wide, setWide] = useState(false)
  // A table wider than the page scrolls sideways, and is then a region the keys can reach.
  useLayoutEffect(() => {
    const el = wrap.current
    if (!el) return
    const fit = () => setWide(el.scrollWidth > el.clientWidth + 1)
    fit()
    if (typeof ResizeObserver === 'undefined') return
    const seen = new ResizeObserver(fit)
    seen.observe(el)
    if (el.firstElementChild) seen.observe(el.firstElementChild)
    return () => seen.disconnect()
  }, [rows.length, columns.length])
  const run = (row: View) => { if (!press.inert) void press.act(row.node.action, row) }
  return (
    <section id={'sdui-in-' + view.id} {...drawn(view)} className="sdui-table" data-look={view.node.props?.look} data-sdui-section={view.id}>
      {state}
      {view.state !== 'empty' && columns.length > 0 && (
        <div ref={wrap} className="sdui-table-wrap" {...(wide ? { tabIndex: 0, role: 'region', 'aria-label': view.label || undefined } : {})}>
          <table aria-rowcount={total && total > rows.length ? total + 1 : undefined}>
            {view.text.title && <caption data-part="title">{view.text.title}</caption>}
            <thead>
              <tr>
                {columns.map((c) => (
                  <th key={c.key} scope="col" data-align={c.align} aria-sort={c.sorted === 'asc' ? 'ascending' : c.sorted === 'desc' ? 'descending' : undefined}>
                    {c.sortable && c.action && view.node.props?.look !== 'facts'
                      ? <button type="button" onClick={() => { if (!press.inert) void press.act(c.action, view) }}>{tx(c.label)}{c.sorted && <span className={'sdui-table-sort ' + c.sorted} aria-hidden="true"><IconDown size={14} /></span>}</button>
                      : tx(c.label)}
                  </th>
                ))}
                {acting && <td />}
              </tr>
            </thead>
            <tbody>
              {rows.map((r) => {
                const p = r.node.props || {}
                const cell = (i: number) => p.cells?.[i] ?? (i === 0 ? r.text.title : '')
                return (
                  <tr key={r.id} {...drawn(r)} data-tone={p.tone}>
                    {columns.map((c, i) => i === 0
                      ? <th key={c.key} scope="row" data-align={c.align}>{r.node.action ? <button type="button" onClick={() => run(r)}>{cell(0) || r.text.title}</button> : cell(0) || r.text.title}</th>
                      : <td key={c.key} data-align={c.align}>{view.node.props?.look === 'facts' && PLACE.test(cell(i)) ? <Place path={cell(i)} /> : <bdi>{cell(i)}</bdi>}</td>)}
                    {acting && <td>{p.actions?.length ? actions(r) : null}</td>}
                  </tr>
                )
              })}
            </tbody>
          </table>
        </div>
      )}
      {next}
    </section>
  )
}
