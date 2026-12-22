// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { memo, useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react'
import { useSearchParams } from 'react-router-dom'
import { date, list, t, tn, tx } from '../../../i18n'
import { IconClose, IconFile, IconPause, IconPlay, IconRefresh } from '../../../icons'
import { Button } from '../../../ui/Button'
import { Chip, Chips } from '../../../ui/Choice'
import { EmptyState } from '../../../ui/EmptyState'
import { Input, Select } from '../../../ui/Field'
import { toast } from '../../../ui/Toast'
import { searchLogEntries, type LogCategory, type LogEntry, type LogHealth, type LogModule, type SearchLogEntriesQuery, type SessionKind } from '../../api/client.generated'
import { Failed } from '../../api/http'
import { useSession } from '../../session'
import { Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { copyText, LEVEL_WORDS, scrollKeys, useVisible } from './shared'

// The live log: newest at the top, so new lines don't push the page around and "Load older" is where you'd look for
// it. Log text is shown as text, always.

const MAX_ROWS = 1000
const PAGE = 200
const TAIL_LIMIT = 500
const POLL_MS = 2000
const POLL_RETRY_MS = 6000
const LONG_ATTRS = ['stack', 'stderr', 'output']
const VALID_SESSION = /^[\w.:-]{1,64}$/

type Row = LogEntry & { key: number }
let nextKey = 1
const tag = (r: LogEntry): Row => ({ ...r, key: nextKey++ })
const hasTime = (at: string) => !!at && !at.startsWith('0001-')

const CLOCK: Intl.DateTimeFormatOptions = { hour: '2-digit', minute: '2-digit', second: '2-digit' }
const DATED: Intl.DateTimeFormatOptions = { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit', second: '2-digit' }
function clock(at: string) {
  if (!hasTime(at)) return ''
  const d = new Date(at)
  return date(d, d.toDateString() === new Date().toDateString() ? CLOCK : DATED)
}

// A copied line keeps the English level word, like the log files.
function rowText(r: LogEntry) {
  const parts = [hasTime(r.time) ? r.time : '', (LEVEL_WORDS[r.level] || r.level).toUpperCase(), r.cat, r.msg]
  if (r.module) parts.push(`module=${r.module}`)
  if (r.session) parts.push(`session=${r.session}`)
  for (const a of r.attrs) parts.push(`${a.key}=${a.value}`)
  return parts.filter(Boolean).join(' ')
}

const rowStops = (li: Element) => [li.querySelector('.lg-head'), ...li.querySelectorAll('.lg-detail pre'), li.querySelector('.lg-detail .lg-actions button')].filter(Boolean) as HTMLElement[]

// Up and down go line by line, through what an open line holds. Left to work out the nearest control, a remote would
// jump from a wide line to the settings menu.
function rowKeys(e: KeyboardEvent<HTMLLIElement>) {
  if (e.defaultPrevented || (e.key !== 'ArrowDown' && e.key !== 'ArrowUp')) return
  const li = e.currentTarget
  const stops = rowStops(li)
  const on = document.activeElement
  const i = on?.closest('.lg-actions') ? stops.length - 1 : stops.indexOf(on as HTMLElement)
  if (i < 0) return
  const down = e.key === 'ArrowDown'
  const next = stops[i + (down ? 1 : -1)]
    || (down ? li.nextElementSibling && rowStops(li.nextElementSibling)[0] : li.previousElementSibling && rowStops(li.previousElementSibling).pop())
  if (!next) return // the first or last line: the arrows carry on as usual
  e.preventDefault()
  next.focus({ preventScroll: true })
  next.scrollIntoView({ block: 'nearest' })
}

// One line. Its open or closed state is its own, so opening one doesn't draw the other thousand again.
const LogRow = memo(function LogRow({ r, catLabel, modLabel, onSession }: { r: Row; catLabel: string; modLabel?: string; onSession: (id: string) => void }) {
  const [open, setOpen] = useState(false)
  const long = r.attrs.filter((a) => LONG_ATTRS.includes(a.key) || a.value.includes('\n'))
  const short = r.attrs.filter((a) => !long.includes(a) && a.value !== '')
  const attr = (...keys: string[]) => r.attrs.find((a) => keys.includes(a.key) && a.value !== '')?.value
  const times = attr('count', 'repeated')
  const req = attr('req')
  const failed = attr('request')
  const copy = async () => toast((await copyText(rowText(r))) ? t('Copied') : t('This browser wouldn’t copy it'))
  return (
    <li className={'lg-row lv-' + r.level + (open ? ' open' : '')} onKeyDown={rowKeys}>
      <button type="button" className="lg-head" aria-expanded={open} onClick={() => setOpen(!open)}>
        <time className="lg-time" dateTime={hasTime(r.time) ? r.time : undefined}>{clock(r.time)}</time>
        <span className="lg-level">{tx(LEVEL_WORDS[r.level]) || r.level}</span>
        <span className="lg-cat">{catLabel}</span>
        <span className="lg-msg">
          {modLabel && <span className="lg-tag">{modLabel}</span>}
          {r.msg}{times && <span className="lg-times"> ×{times}</span>}
          {r.explain && <span className="lg-hint">{tx(r.explain.title)}</span>}
        </span>
      </button>
      {open && (
        <div className="lg-detail">
          {r.explain && (
            <div className="lg-explain">
              <b>{tx(r.explain.title)}</b>
              <p>{tx(r.explain.what)}</p>
              <p><b>{t('What to do:')}</b> {tx(r.explain.fix)}</p>
            </div>
          )}
          {(short.length > 0 || r.session || r.module) && (
            <dl className="lg-attrs">
              {r.module && <div><dt>{t('module')}</dt><dd>{r.module}</dd></div>}
              {r.session && <div><dt>{t('session')}</dt><dd>{r.session}</dd></div>}
              {short.map((a, i) => <div key={i}><dt>{a.key}</dt><dd>{a.value}</dd></div>)}
            </dl>
          )}
          {long.map((a, i) => (
            <div key={i} className="lg-long">
              <div className="lg-long-name">{a.key}</div>
              <pre className="lg-pre" tabIndex={0} aria-label={a.key} onKeyDown={scrollKeys}>{a.value}</pre>
            </div>
          ))}
          <div className="lg-actions">
            {(r.session || req) && <Button size="sm" onClick={() => onSession((r.session || req)!)}>{t('Show everything from this session')}</Button>}
            {r.session && req && <Button size="sm" variant="ghost" onClick={() => onSession(req)}>{t('Only this request')}</Button>}
            {failed && <Button size="sm" variant="ghost" onClick={() => onSession(failed)}>{t('Show the request that failed')}</Button>}
            <Button size="sm" variant="ghost" onClick={copy}>{t('Copy')}</Button>
          </div>
        </div>
      )}
    </li>
  )
})

export function Viewer({ categories, modules, kinds, onHealth }: { categories: LogCategory[]; modules: LogModule[]; kinds: SessionKind[]; onHealth: (h: LogHealth) => void }) {
  const { http } = useSession()
  const [params, setParams] = useSearchParams()
  const session = VALID_SESSION.test(params.get('session') || '') ? params.get('session')! : ''
  const moduleId = VALID_SESSION.test(params.get('module') || '') ? params.get('module')!.toLowerCase() : ''
  const kind = kinds.some((k) => k.id === params.get('kind')) ? params.get('kind')! : ''
  const [level, setLevel] = useState('')
  const [cats, setCats] = useState<string[]>([])
  const [text, setText] = useState('')
  const [q, setQ] = useState('')
  const [sessionText, setSessionText] = useState(session)
  const [rows, setRows] = useState<Row[] | null>(null)
  const [error, setError] = useState('')
  const [pollFailed, setPollFailed] = useState(false)
  const [live, setLive] = useState(true)
  const [older, setOlder] = useState<'more' | 'loading' | 'done'>('more')
  const [skipped, setSkipped] = useState(false)
  const [said, setSaid] = useState('')
  const visible = useVisible()
  const last = useRef(0)
  const generation = useRef(0) // answers to an older question are thrown away
  const missingNewest = useRef(false) // "Load older" pushed the newest lines out
  const back = useRef<HTMLButtonElement | null>(null)
  const jumped = useRef(false)

  useEffect(() => { const timer = setTimeout(() => setQ(text.trim()), 400); return () => clearTimeout(timer) }, [text])
  useEffect(() => { setSessionText(session) }, [session])

  const query = useMemo<SearchLogEntriesQuery>(() => ({
    ...(level ? { level } : {}),
    ...(cats.length ? { cat: cats.join(',') } : {}),
    ...(session ? { session } : {}),
    ...(moduleId ? { module: moduleId } : {}),
    ...(kind && !session ? { kind } : {}),
    ...(q ? { q } : {}),
  }), [level, cats, session, moduleId, kind, q])

  const load = useCallback(async () => {
    const g = ++generation.current
    setRows(null); setError(''); setSkipped(false); setOlder('more'); setPollFailed(false)
    missingNewest.current = false
    try {
      const p = await searchLogEntries(http, { ...query, limit: PAGE })
      if (g !== generation.current) return
      last.current = p.newest
      onHealth(p.health)
      setRows(p.entries.map(tag).reverse())
    } catch (e) {
      if (g === generation.current) { setRows([]); setError(why(e)) }
    }
  }, [http, query, onHealth])
  useEffect(() => { void load() }, [load])

  // The live tail, only while the page can be seen. The next request is only asked for when the last has come back,
  // so a slow server is never queued up on.
  const ready = rows !== null && !error
  useEffect(() => {
    if (!live || !visible || !ready) return
    let stop = false
    let timer = 0
    const tick = async () => {
      const g = generation.current
      try {
        const p = await searchLogEntries(http, { ...query, limit: TAIL_LIMIT, after: last.current })
        if (stop || g !== generation.current) return
        setPollFailed(false)
        onHealth(p.health)
        if (p.newest < last.current) { void load(); return } // the server restarted, and counts from the start again
        last.current = p.newest
        if (p.more) setSkipped(true)
        if (p.entries.length) {
          const added = p.entries.map(tag).reverse()
          setRows((old) => {
            const all = [...added, ...(old || [])]
            return all.length > MAX_ROWS ? all.slice(0, MAX_ROWS) : all
          })
          setOlder((o) => (o === 'done' ? 'more' : o))
          const bad = p.entries.filter((e) => e.level === 'error' || e.level === 'crash').length
          if (bad) setSaid(tn('A new error in the log', '{count} new errors in the log', bad))
        }
        timer = window.setTimeout(tick, POLL_MS)
      } catch {
        if (!stop) { setPollFailed(true); timer = window.setTimeout(tick, POLL_RETRY_MS) }
      }
    }
    timer = window.setTimeout(tick, POLL_MS)
    return () => { stop = true; clearTimeout(timer) }
  }, [http, live, visible, ready, query, load, onHealth])

  const loadOlder = async () => {
    const oldest = [...(rows || [])].reverse().find((r) => hasTime(r.time))
    const g = generation.current
    setOlder('loading')
    try {
      const p = await searchLogEntries(http, { ...query, limit: PAGE, history: true, ...(oldest ? { before: oldest.time } : {}) })
      if (g !== generation.current) return
      setOlder(!p.more && p.entries.length < PAGE ? 'done' : 'more')
      const all = [...(rows || []), ...p.entries.map(tag).reverse()]
      if (all.length > MAX_ROWS) {
        // To stay within the limit the newest lines go, so the tail waits.
        missingNewest.current = true
        setLive(false)
        setRows(all.slice(all.length - MAX_ROWS))
      } else setRows(all)
    } catch (e) {
      if (g !== generation.current) return
      setOlder('more')
      toast(e instanceof Failed && e.code === 'busy' ? t('Another search of the log files is running. Try again in a moment.') : why(e), { tone: 'warn' })
    }
  }

  const resume = () => {
    setLive(true)
    if (missingNewest.current) void load()
  }

  // The address holds the session, module and kind; the rest is the page's own.
  const address = useCallback((change: Record<string, string>, replace = true) => setParams((p) => {
    const n = new URLSearchParams(p)
    for (const [k, v] of Object.entries(change)) if (v) n.set(k, v); else n.delete(k)
    return n
  }, { replace }), [setParams])

  const goSession = useCallback((id: string) => {
    jumped.current = true
    setLive(true)
    setLevel(''); setCats([]); setText(''); setQ('') // everything means everything
    address({ tab: '', module: '', kind: '', session: id }, false)
    setSaid(t('Showing everything from this session'))
  }, [address])
  // Focus was on a line that has gone: bring it to the way back.
  useEffect(() => {
    if (session && jumped.current) { jumped.current = false; back.current?.focus() }
  }, [session])

  const commitSession = () => {
    const v = sessionText.trim()
    if (v === session) return
    if (v && !VALID_SESSION.test(v)) { toast(t('That doesn’t look like a session ID'), { tone: 'warn' }); return }
    address({ session: v })
  }

  const toggleCat = (id: string) => setCats((c) => (c.includes(id) ? c.filter((x) => x !== id) : [...c, id]))
  const clearFilters = () => { setLevel(''); setCats([]); setText(''); setQ(''); address({ module: '', kind: '' }) }
  const filtered = !!(level || cats.length || text.trim() || moduleId || kind)
  // The sessions of the chosen kind seen in what is shown, newest first, to follow one end to end.
  const kindSessions = useMemo(() => {
    if (!kind || kind === 'audit' || !rows) return []
    const seen: string[] = []
    for (let i = 0; i < rows.length && seen.length < 12; i++) {
      const id = rows[i].session
      if (id && !seen.includes(id)) seen.push(id)
    }
    return seen
  }, [kind, rows])
  const labels = useMemo(() => new Map(categories.map((c) => [c.id, c.label])), [categories])
  const modNames = useMemo(() => new Map(modules.map((m) => [m.id, m.name])), [modules])

  return (
    <Section title={t('Live log')} desc={t('Newest first. Open a line for its details, what it means and what to do.')}
      actions={(
        <div className="lg-live">
          <span className={'set-pill' + (live && visible ? ' live' : '')}>{live ? (visible ? t('Live') : t('Waiting')) : t('Paused')}</span>
          {live
            ? <Button size="sm" icon={<IconPause />} onClick={() => setLive(false)}>{t('Pause')}</Button>
            : <Button size="sm" icon={<IconPlay />} onClick={resume}>{t('Resume')}</Button>}
        </div>
      )}>
      <div className="app-pad">
        <div className="lg-filters">
          <label className="lg-field">{t('Show')}
            <Select value={level} onChange={(e) => setLevel(e.target.value)} options={[
              { value: '', label: t('Everything') }, { value: 'info', label: t('Normal and above') },
              { value: 'warn', label: t('Warnings and errors') }, { value: 'error', label: t('Errors only') },
            ]} />
          </label>
          <label className="lg-field">{t('Module')}
            <Select value={moduleId} onChange={(e) => address({ module: e.target.value })} options={[
              { value: '', label: t('All') }, ...modules.map((m) => ({ value: m.id, label: m.name })),
              ...(moduleId && !modNames.has(moduleId) ? [{ value: moduleId, label: moduleId }] : []),
            ]} />
          </label>
          {kinds.length > 0 && (
            <label className="lg-field">{t('Follow')}
              <Select value={kind} onChange={(e) => address({ kind: e.target.value })} aria-describedby={kind && !session ? 'lg-follow-help' : undefined}
                options={[{ value: '', label: t('Anything') }, ...kinds.map((k) => ({ value: k.id, label: tx(k.label) }))]} />
            </label>
          )}
          <label className="lg-field grow">{t('Search')}
            <Input type="search" value={text} placeholder={t('Words anywhere in a line')} maxLength={200} onChange={(e) => setText(e.target.value)} />
          </label>
          <label className="lg-field">{t('Session')}
            <Input type="search" value={sessionText} placeholder={t('A session or request ID')} spellCheck={false} autoCapitalize="off" maxLength={64}
              onChange={(e) => setSessionText(e.target.value)} onBlur={commitSession} onKeyDown={(e) => { if (e.key === 'Enter') commitSession() }} />
          </label>
        </div>
        <details className="lg-cats">
          <summary>{cats.length ? t('Areas: {areas}', { areas: list(cats.map((c) => tx(labels.get(c)) || c)) }) : t('Areas: all')}</summary>
          <Chips label={t('Areas')}>
            {categories.map((c) => <Chip key={c.id} selected={cats.includes(c.id)} onClick={() => toggleCat(c.id)}>{tx(c.label)}</Chip>)}
          </Chips>
        </details>
        {filtered && <Button size="sm" variant="ghost" className="lg-clear" icon={<IconClose />} onClick={clearFilters}>{t('Clear filters')}</Button>}
        {kind && !session && (
          <div className="lg-follow" id="lg-follow-help">
            {kind === 'audit'
              ? <span>{t('Audit lines: changes that are always recorded, with who made them, whatever the levels say.')}</span>
              : <span>{kindSessions.length ? t('Choose one to see it from start to end, on the server, in modules and in the apps:') : t('Lines from this kind of work will appear here. Choose one to follow it from start to end.')}</span>}
            {kindSessions.length > 0 && (
              <div className="chips">
                {kindSessions.map((id) => <button key={id} type="button" className="chip" onClick={() => goSession(id)}><code>{id}</code></button>)}
              </div>
            )}
          </div>
        )}
        {session && (
          <div className="lg-session">
            <span>{t('Everything from session {session}, including older log files.', { session })}</span>
            <Button ref={back} size="sm" onClick={() => address({ session: '' }, false)}>{t('Back to all lines')}</Button>
          </div>
        )}
        {pollFailed && <div className="warn-box lg-note" role="status">{t('The server isn’t answering. Still trying.')}</div>}
        {skipped && <div className="warn-box lg-note" role="status">{t('Lines arrived faster than they could be shown, so some in between are missing. Use Load older or the log files to see them.')}</div>}
        <p className="sr-only" role="status">{said}</p>

        {rows === null ? <Spinner />
          : error ? <div className="error lg-note" role="alert">{error}<div className="lg-note-actions"><Button size="sm" icon={<IconRefresh />} onClick={() => void load()}>{t('Try again')}</Button></div></div>
          : rows.length === 0 ? (
            <EmptyState icon={<IconFile />} title={filtered || session ? t('No lines match') : t('Nothing logged yet')}
              text={filtered || session ? t('Nothing recorded so far fits these filters. New lines will appear here as they arrive.') : t('New lines will appear here as they arrive.')} />
          ) : (
            <ul className="lg-list">
              {rows.map((r) => <LogRow key={r.key} r={r} catLabel={tx(labels.get(r.cat)) || r.cat} modLabel={r.module ? modNames.get(r.module) || r.module : undefined} onSession={goSession} />)}
            </ul>
          )}
        {rows !== null && !error && (
          <div className="lg-foot">
            {older === 'done'
              ? <span className="muted" role="status">{t('That’s everything the log files hold.')}</span>
              : <Button size="sm" busy={older === 'loading'} onClick={() => void loadOlder()}>{older === 'loading' ? t('Looking…') : rows.length ? t('Load older') : t('Search older log files')}</Button>}
            {rows.length >= MAX_ROWS && <span className="muted">{tn('Showing the {count} line that fits here.', 'Showing the {count} lines that fit here.', MAX_ROWS)}</span>}
          </div>
        )}
      </div>
    </Section>
  )
}
