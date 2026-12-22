// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { memo, useCallback, useEffect, useId, useMemo, useRef, useState, useSyncExternalStore, type FormEvent, type KeyboardEvent } from 'react'
import { useSearchParams } from 'react-router-dom'
import { announce } from '../../../announce'
import { date, list, num, t, tn, tx } from '../../../i18n'
import { IconClose, IconFile } from '../../../icons'
import { Button } from '../../../ui/Button'
import { Chip, Chips } from '../../../ui/Choice'
import { EmptyState } from '../../../ui/EmptyState'
import { Field, Input, Select, Switch } from '../../../ui/Field'
import { Notice } from '../../../ui/Notice'
import { toast } from '../../../ui/Toast'
import { searchLogEntries, type LogEntry, type LogHealth, type LogSettings } from '../../api/client.generated'
import { CopyByHand } from '../../screens/CopyByHand'
import { copyText } from '../../screens/files'
import { useSession } from '../../session'
import { LoadFailed, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { attr, details, lastSeen, lineText, MOST, newerQuery, ofRequest, ofSession, plainName, sessionsIn, toQuery, withNewer, withOlder, type Filters, type Line } from './model'
import { levelName } from './words'

// Reading the log, newest first, a page at a time. New lines are asked for only while the person follows it and looks.

const PAGE = 200
const NEWER = 500
const EVERY_MS = 2000
const RETRY_MS = 6000

let nextKey = 1
// The server gives the oldest first.
const lines = (entries: LogEntry[]): Line[] => entries.map((e) => ({ ...e, key: nextKey++ })).reverse()

const watchVisible = (changed: () => void) => { document.addEventListener('visibilitychange', changed); return () => document.removeEventListener('visibilitychange', changed) }
const useVisible = () => useSyncExternalStore(watchVisible, () => !document.hidden)

const clock = (when: string) => {
  const at = new Date(when)
  const time: Intl.DateTimeFormatOptions = { hour: '2-digit', minute: '2-digit', second: '2-digit' }
  return date(at, at.toDateString() === new Date().toDateString() ? time : { day: 'numeric', month: 'short', ...time })
}

// Up and Down go line by line, and through the blocks and buttons of an open one. A block that still has text out of
// sight scrolls first.
const STOPS = '.lg-head, .lg-detail .lg-pre, .lg-detail .lg-actions button'
function moveAlong(e: KeyboardEvent<HTMLUListElement>) {
  if (e.defaultPrevented || (e.key !== 'ArrowDown' && e.key !== 'ArrowUp')) return
  const down = e.key === 'ArrowDown'
  const on = document.activeElement as HTMLElement
  if (on.matches('.lg-pre') && (down ? on.scrollTop + on.clientHeight < on.scrollHeight - 1 : on.scrollTop > 0)) {
    e.preventDefault()
    on.scrollBy({ top: down ? 60 : -60 })
    return
  }
  const stops = [...e.currentTarget.querySelectorAll<HTMLElement>(STOPS)]
  const next = stops[stops.indexOf(on) + (down ? 1 : -1)]
  // Before the first and after the last the arrows do what they do everywhere.
  if (!stops.includes(on) || !next) return
  e.preventDefault()
  next.focus({ preventScroll: true })
  next.scrollIntoView({ block: 'nearest' })
}

export function Viewer({ view, onHealth }: { view: LogSettings; onHealth: (h: LogHealth) => void }) {
  const { http } = useSession()
  const [params, setParams] = useSearchParams()
  const named = (key: string) => { const v = params.get(key) ?? ''; return plainName(v) ? v : '' }
  const asId = params.get('request') ?? ''
  const request = /^[\w.:-]{1,64}$/.test(asId) ? asId : ''
  const session = named('session'), module = named('module').toLowerCase()
  const kind = view.kinds.some((k) => k.id === params.get('kind')) ? params.get('kind')! : ''
  const [level, setLevel] = useState('')
  const [cats, setCats] = useState<string[]>([])
  const [until, setUntil] = useState('')
  const [typed, setTyped] = useState('')
  const [text, setText] = useState('')
  useEffect(() => { const timer = window.setTimeout(() => setText(typed.trim()), 400); return () => window.clearTimeout(timer) }, [typed])
  const filters: Filters = useMemo(() => ({ level, cats, session, request, module, kind, text, until }), [level, cats, session, request, module, kind, text, until])

  const [shown, setShown] = useState<Line[] | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [older, setOlder] = useState<'more' | 'busy' | 'none'>('more')
  const [follow, setFollow] = useState(false)
  const [lost, setLost] = useState(false)
  const [skipped, setSkipped] = useState(false)
  // Older lines pushed the newest out: following starts over from the top.
  const cut = useRef(false)
  const seen = useRef(0)
  // Answers to an older question are thrown away.
  const asked = useRef(0)
  const visible = useVisible()

  const load = useCallback(async () => {
    const mine = ++asked.current
    setShown(null); setFailed(null); setOlder('more'); setLost(false); setSkipped(false)
    cut.current = false
    try {
      const page = await searchLogEntries(http, toQuery(filters, { limit: PAGE }))
      if (mine !== asked.current) return
      onHealth(page.health)
      seen.current = lastSeen(page.entries, page.newest, 0, !!(filters.session || filters.request || filters.until))
      setShown(lines(page.entries))
    } catch (e) { if (mine === asked.current) setFailed(e) }
  }, [http, filters, onHealth])
  useEffect(() => { void load(); return () => { asked.current++ } }, [load])

  // The next ask waits for the last answer, so a slow server never gets a queue.
  const ready = shown !== null
  const following = follow && !until
  useEffect(() => {
    if (!following || !visible || !ready) return
    let stop = false
    let timer = 0
    const tick = async () => {
      const mine = asked.current
      try {
        const page = await searchLogEntries(http, newerQuery(filters, seen.current, NEWER))
        if (stop || mine !== asked.current) return
        setLost(false)
        onHealth(page.health)
        // The server started again, and counts from the start.
        if (page.newest < seen.current) { void load(); return }
        seen.current = lastSeen(page.entries, page.newest, seen.current, false)
        if (page.entries.length >= NEWER) setSkipped(true)
        const added = lines(ofRequest(ofSession(page.entries, filters.session), filters.request))
        if (added.length) {
          setShown((was) => withNewer(was ?? [], added))
          setOlder((o) => (o === 'none' ? 'more' : o))
          const bad = added.filter((e) => e.level === 'error' || e.level === 'crash').length
          if (bad) announce(tn('A new error in the log', '{count} new errors in the log', bad))
        }
        timer = window.setTimeout(tick, EVERY_MS)
      } catch {
        if (!stop) { setLost(true); timer = window.setTimeout(tick, RETRY_MS) }
      }
    }
    void tick()
    return () => { stop = true; window.clearTimeout(timer) }
  }, [following, visible, ready, http, filters, load, onHealth])

  const loadOlder = async () => {
    const mine = asked.current
    const oldest = shown?.at(-1)
    setOlder('busy')
    try {
      const page = await searchLogEntries(http, toQuery(filters, { limit: PAGE, history: true, ...(oldest ? { before: oldest.time } : {}) }))
      if (mine !== asked.current) return
      setOlder(page.entries.length < PAGE ? 'none' : 'more')
      const joined = withOlder(shown ?? [], lines(page.entries))
      if (joined.cut) { cut.current = true; setFollow(false) }
      setShown(joined.lines)
    } catch (e) {
      if (mine !== asked.current) return
      setOlder('more')
      toast(why(e), { tone: 'danger' })
    }
  }

  const address = useCallback((set: Record<string, string>, replace = true) => setParams((was) => {
    const next = new URLSearchParams(was)
    for (const [k, v] of Object.entries(set)) if (v) next.set(k, v); else next.delete(k)
    return next
  }, { replace }), [setParams])

  const reset = useCallback(() => { setLevel(''); setCats([]); setTyped(''); setText(''); setUntil('') }, [])
  const clear = () => { reset(); address({ module: '', kind: '', request: '' }) }
  const filtered = !!(level || cats.length || typed.trim() || module || kind || until)

  // Everything of one session: no other filter may hide a part of it. Focus was on a line that goes, so it moves to the way back.
  const back = useRef<HTMLButtonElement>(null)
  const jumped = useRef(false)
  const goSession = useCallback((id: string) => {
    jumped.current = true
    reset()
    address({ session: id, request: '', module: '', kind: '', tab: '' }, false)
    announce(t('Showing everything from this session'))
  }, [address, reset])
  useEffect(() => { if ((session || request) && jumped.current) { jumped.current = false; back.current?.focus() } }, [session, request])
  const goRequest = useCallback((id: string) => {
    jumped.current = true
    reset()
    address({ request: id, session: '', module: '', kind: '', tab: '' }, false)
    announce(t('Showing everything from this request'))
  }, [address, reset])

  const areas = useMemo(() => new Map(view.categories.map((c) => [c.id, c.label])), [view.categories])
  const modules = view.modules.map((m) => m.id)
  const sessions = kind && kind !== 'audit' && !session ? sessionsIn(shown ?? []) : []
  const [byHand, setByHand] = useState('')
  const copy = useCallback(async (e: LogEntry) => { const words = lineText(e); if (await copyText(words)) toast(t('Copied')); else setByHand(words) }, [])
  const followId = useId()

  return (
    <Section title={t('Viewer')} desc={t('Newest first. Open a line for its details.')} actions={(
      <div className="lg-live">
        {following && <span className={'set-pill' + (visible && !lost ? ' live' : '')}>{visible && !lost ? t('Live') : t('Waiting')}</span>}
        <span id={followId}>{t('Follow new lines')}</span>
        <Switch labelledBy={followId} checked={following} disabled={!!until} onChange={(on) => { setFollow(on); if (on && cut.current) void load() }} />
      </div>
    )}>
      <div className="lg-filters" role="search" aria-label={t('Search the log')}>
        <Field className="lg-field grow" label={t('Search')}><Input type="search" value={typed} placeholder={t('Words anywhere in a line')} onChange={(e) => setTyped(e.target.value)} /></Field>
        <Field className="lg-field" label={t('Show')}>
          <Select value={level} onChange={(e) => setLevel(e.target.value)}
            options={[{ value: '', label: t('Everything') }, { value: 'info', label: t('Normal and above') }, { value: 'warn', label: t('Warnings and errors') }, { value: 'error', label: t('Errors only') }]} />
        </Field>
        <Field className="lg-field" label={t('Module')}>
          <Select value={module} onChange={(e) => address({ module: e.target.value })}
            options={[{ value: '', label: t('All') }, ...[...new Set([...modules.map((m) => m.toLowerCase()), ...(module ? [module] : [])])].map((m) => ({ value: m, label: m }))]} />
        </Field>
        <Field className="lg-field" label={t('Kind of work')}>
          <Select value={kind} disabled={!!session} onChange={(e) => address({ kind: e.target.value })}
            options={[{ value: '', label: t('Any') }, ...view.kinds.map((k) => ({ value: k.id, label: tx(k.label) }))]} />
        </Field>
        <SessionField key={session} session={session} go={(id) => (id ? goSession(id) : address({ session: '' }))} />
        <Field className="lg-field" label={t('Before')}><Input type="datetime-local" value={until} onChange={(e) => setUntil(e.target.value)} /></Field>
      </div>
      <details className="lg-cats">
        <summary>{cats.length ? t('Areas: {areas}', { areas: list(cats.map((c) => tx(areas.get(c)) || c)) }) : t('Areas: all')}</summary>
        <Chips label={t('Areas')}>
          {view.categories.map((c) => <Chip key={c.id} selected={cats.includes(c.id)} onClick={() => setCats((was) => (was.includes(c.id) ? was.filter((x) => x !== c.id) : [...was, c.id]))}>{tx(c.label)}</Chip>)}
        </Chips>
      </details>
      {filtered && <Button size="sm" variant="ghost" className="lg-clear" icon={<IconClose />} onClick={clear}>{t('Clear filters')}</Button>}
      {kind && !session && (
        <div className="lg-follow">
          <span>{kind === 'audit' ? t('Changes that are always recorded, with who made them, whatever the levels say.')
            : sessions.length ? t('Choose one to see it from start to end:') : t('Nothing of this kind among these lines yet.')}</span>
          {sessions.length > 0 && <Chips label={t('Sessions')}>{sessions.map((id) => <Chip key={id} onClick={() => goSession(id)}><code>{id}</code></Chip>)}</Chips>}
        </div>
      )}
      {session && (
        <div className="lg-session">
          <span>{t('Everything from session {session}, older log files too.', { session })}</span>
          <Button ref={back} size="sm" onClick={() => address({ session: '' }, false)}>{t('Back to all lines')}</Button>
        </div>
      )}
      {request && (
        <div className="lg-session">
          <span>{t('Everything from request {request}, older log files too.', { request })}</span>
          <Button ref={back} size="sm" onClick={() => address({ request: '' }, false)}>{t('Back to all lines')}</Button>
        </div>
      )}
      {lost && <Notice tone="warn">{t('The server isn’t answering. Still trying.')}</Notice>}
      {skipped && <Notice tone="warn">{t('Lines came faster than they could be shown, so some in between are missing. They are in the log files.')}</Notice>}

      {failed ? <LoadFailed what={t('The log')} why={why(failed)} retry={() => void load()} />
        : !shown ? <Spinner />
        : <>
          {shown.length === 0 ? <EmptyState icon={<IconFile />} title={filtered || session || request ? t('No lines match') : t('Nothing logged yet')} text={older === 'more' ? t('Older lines may be in the log files.') : undefined} /> : (
            <ul className="lg-list" aria-label={t('Lines of the log')} onKeyDown={moveAlong}>
              {shown.map((e) => <Entry key={e.key} e={e} area={tx(areas.get(e.cat)) || e.cat} goSession={goSession} goRequest={goRequest} copy={copy} />)}
            </ul>
          )}
          <div className="lg-foot">
            {older === 'none' ? <span className="muted" role="status">{t('That’s everything the log files hold.')}</span>
              : <Button size="sm" busy={older === 'busy'} onClick={() => void loadOlder()}>{shown.length ? t('Load older') : t('Search older log files')}</Button>}
            {shown.length >= MOST && <span className="muted">{t('Showing {n} lines, the most that fit here.', { n: num(MOST) })}</span>}
          </div>
        </>}
      {byHand && <CopyByHand text={byHand} onClose={() => setByHand('')} />}
    </Section>
  )
}

/** The session to show, taken when it's whole: with Enter, or on leaving the field. */
function SessionField({ session, go }: { session: string; go: (id: string) => void }) {
  const [typed, setTyped] = useState(session)
  const [problem, setProblem] = useState('')
  const take = (e?: FormEvent) => {
    e?.preventDefault()
    const id = typed.trim()
    if (id === session) return
    if (id && !plainName(id)) { setProblem(t('That doesn’t look like a session’s ID.')); return }
    go(id)
  }
  return (
    <form className="lg-field" noValidate onSubmit={take}>
      <Field label={t('Session')} error={problem}>
        <Input type="search" value={typed} placeholder={t('A session’s ID')} spellCheck={false} autoCapitalize="off" onChange={(e) => { setTyped(e.target.value); setProblem('') }} onBlur={() => take()} />
      </Field>
    </form>
  )
}

// One line. Whether it's open is its own, so opening one doesn't draw the others again.
const Entry = memo(function Entry({ e, area, goSession, goRequest, copy }: { e: LogEntry; area: string; goSession: (id: string) => void; goRequest: (id: string) => void; copy: (e: LogEntry) => void }) {
  const [open, setOpen] = useState(false)
  const id = useId()
  const times = Number(attr(e, 'count') || attr(e, 'repeated'))
  return (
    <li className={'lg-row lv-' + e.level + (open ? ' open' : '')}>
      <button type="button" className="lg-head" aria-expanded={open} aria-controls={open ? id : undefined} onClick={() => setOpen(!open)}>
        <time className="lg-time" dateTime={e.time}>{clock(e.time)}</time>
        <span className="lg-level">{levelName(e.level)}</span>
        <span className="lg-cat">{area}</span>
        <span className="lg-msg">{e.module && <span className="lg-tag">{e.module}</span>}<bdi>{e.msg}</bdi>{times > 1 && <span className="lg-times"> ×{num(times)}</span>}</span>
      </button>
      {open && <Details id={id} e={e} goSession={goSession} goRequest={goRequest} copy={copy} />}
    </li>
  )
})

function Details({ id, e, goSession, goRequest, copy }: { id: string; e: LogEntry; goSession: (id: string) => void; goRequest: (id: string) => void; copy: (e: LogEntry) => void }) {
  const { short, long } = details(e.attrs)
  const facts = [[t('Time'), e.time], ...(e.module ? [[t('Module'), e.module]] : []), ...(e.session ? [[t('Session'), e.session]] : []), ...(e.request ? [[t('Request'), e.request]] : []), ...(e.audit ? [[t('Audit record'), t('Yes')]] : []), ...short.map((a) => [a.key, a.value])]
  return (
    <div className="lg-detail" id={id}>
      <dl className="lg-attrs">{facts.map(([k, v], i) => <div key={i}><dt>{k}</dt><dd><bdi>{v}</bdi></dd></div>)}</dl>
      {long.map((a, i) => (
        <div key={i} className="lg-long">
          <div className="lg-long-name">{a.key}</div>
          <pre className="lg-pre" dir="ltr" tabIndex={0} role="region" aria-label={a.key}>{a.value}</pre>
        </div>
      ))}
      <div className="lg-actions">
        {e.session && <Button size="sm" onClick={() => goSession(e.session!)}>{t('Show everything from this session')}</Button>}
        {e.request && <Button size="sm" variant="ghost" onClick={() => goRequest(e.request!)}>{t('Show everything from this request')}</Button>}
        <Button size="sm" variant="ghost" onClick={() => copy(e)}>{t('Copy')}</Button>
      </div>
    </div>
  )
}
