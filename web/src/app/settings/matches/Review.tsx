// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// One list of titles to decide on. A title opens to its suggestions; one is accepted, searched for, or the title is
// left as it is. Several can be ticked and decided together. Whatever was done last can be undone from the bar.

import { lazy, Suspense, useCallback, useEffect, useRef, useState, type FormEvent } from 'react'
import { num, t, tn } from '../../../i18n'
import { IconCheck } from '../../../icons'
import { Button } from '../../../ui/Button'
import { EmptyState } from '../../../ui/EmptyState'
import { Field, Input } from '../../../ui/Field'
import { Dialog } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import {
  acceptMatches, bulkEditTitles, getSuggesting, leaveTitle, matchTitle, previewTitleMatch, searchTitleMatches, startSuggesting, stopSuggesting,
  suggestTitleMatches, undoMetaBatch, unmatchTitle,
  type MatchCandidate, type MatchPreview, type MatchQueue, type QueueRow, type SuggestRun,
} from '../../api/client.generated'
import { useSession } from '../../session'
import { Bar } from '../../ui/parts'
import { why } from '../../words'
import { firstChoices, keeps, keyOf, PAGE, sureOnes, tagsOf, type Queue } from './logic'
import { Renumber } from './Renumber'

const EditDetails = lazy(() => import('../../edit/EditDetails').then((m) => ({ default: m.EditDetails })))

export const stateName = (state: string): string => {
  switch (state) {
    case 'unmatched': return t('No match')
    case 'low': return t('Not sure')
    case 'ok': return t('Looks right')
    case 'manual': return t('You chose this')
    case 'none': return t('Left alone')
    default: return state
  }
}

const named = (c: { title: string; year?: number }) => (c.year ? `${c.title} (${c.year})` : c.title)
/** What was done last, and the groups of changes that take it back. */
type Done = { words: string; batches: string[] }

const typing = (e: KeyboardEvent) => {
  const el = e.target as HTMLElement | null
  return !!el?.closest('input, textarea, select, [contenteditable="true"]') || !!document.querySelector('[role="dialog"], [role="alertdialog"]')
}

export function Review({ queue, tab, library, search, page, toPage, reload }: { queue: MatchQueue; tab: Queue; library: string; search: string; page: number; toPage: (n: number) => void; reload: () => void }) {
  const { http } = useSession()
  const rows = queue.rows
  const [at, setAt] = useState(-1)
  const [ticked, setTicked] = useState<Set<string>>(new Set())
  const [busy, setBusy] = useState('')
  const [done, setDone] = useState<Done | null>(null)
  const [renumber, setRenumber] = useState<QueueRow | null>(null)
  const [together, setTogether] = useState(false)
  const [editing, setEditing] = useState<QueueRow | null>(null)
  const list = useRef<HTMLUListElement>(null)

  const act = useCallback(async (what: string, run: () => Promise<Done | null>) => {
    if (busy) return
    setBusy(what)
    try { const d = await run(); if (d) setDone(d); setTicked(new Set()); reload() } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy('') }
  }, [busy, reload])

  const accept = (row: QueueRow, c: MatchCandidate, fields?: string[]) => act(keyOf(row), async () => {
    const r = await matchTitle(http, row.target, row.id, { source: c.source, id: c.id, ...(fields ? { fields } : {}) })
    return { words: t('{title} is now {match}', { title: row.title, match: named(c) }), batches: [r.batch] }
  })
  const leave = (row: QueueRow) => act(keyOf(row), async () => {
    const keep = keeps(row)
    const r = await leaveTitle(http, row.target, row.id, { keep })
    return { words: keep ? t('{title} kept as it is', { title: row.title }) : t('{title} left with no match', { title: row.title }), batches: [r.batch] }
  })
  const wrong = (row: QueueRow) => act(keyOf(row), async () => {
    const r = await unmatchTitle(http, row.target, row.id)
    return { words: t('{title} has no match now', { title: row.title }), batches: [r.batch] }
  })
  const undo = useCallback(() => {
    if (!done) return
    void act('undo', async () => {
      let undone = 0
      for (const batch of done.batches) undone += (await undoMetaBatch(http, { batch })).undone
      setDone(null)
      toast(tn('{count} change put back', '{count} changes put back', undone))
      return null
    })
  }, [act, done, http])

  const chosen = rows.filter((r) => ticked.has(keyOf(r)))
  const tick = (row: QueueRow) => setTicked((was) => { const next = new Set(was); const k = keyOf(row); if (next.has(k)) next.delete(k); else next.add(k); return next })
  const acceptChosen = () => act('group', async () => {
    const r = await acceptMatches(http, { choices: firstChoices(chosen) })
    if (r.failed.length) toast(tn('{count} title could not be matched', '{count} titles could not be matched', r.failed.length), { tone: 'warn' })
    return r.batches.length ? { words: tn('{count} title matched', '{count} titles matched', r.done), batches: r.batches } : null
  })
  const leaveChosen = () => act('group', async () => {
    const batches: string[] = []
    for (const row of chosen) batches.push((await leaveTitle(http, row.target, row.id, { keep: keeps(row) })).batch)
    return { words: tn('{count} title left as it is', '{count} titles left as they are', batches.length), batches }
  })

  // The keys of the list. They are off while something is typed or a dialog is open.
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.ctrlKey || e.metaKey || e.altKey || typing(e)) return
      const k = e.key.toLowerCase()
      const row = rows[at]
      const move = (to: number) => {
        if (!rows.length) return
        const next = Math.max(0, Math.min(rows.length - 1, to))
        setAt(next)
        list.current?.querySelectorAll<HTMLElement>('.mx-open')[next]?.focus()
      }
      if (k === 'j') move(at + 1)
      else if (k === 'k') move(at - 1)
      else if (k === 'u' && done) undo()
      else if (!row) return
      else if (k === 'a' && row.suggestions[0]) void accept(row, row.suggestions[0])
      else if (k >= '1' && k <= '6' && row.suggestions[Number(k) - 1]) void accept(row, row.suggestions[Number(k) - 1])
      else if (k === 'l') void leave(row)
      else if (k === 'x') tick(row)
      else return
      e.preventDefault()
    }
    document.addEventListener('keydown', key)
    return () => document.removeEventListener('keydown', key)
  }) // every draw: it reads what is highlighted now

  const sure = sureOnes(rows)
  const pages = Math.max(1, Math.ceil(queue.total / PAGE))
  return (
    <>
      <SuggestAll library={library} reload={reload} />
      {rows.length === 0 ? (
        <EmptyState title={search ? t('No title has “{search}” in its name', { search }) : tab === 'review' ? t('Nothing needs a look') : t('No titles here')}
          text={!search && tab === 'review' ? t('Every title has a match the server is sure of, or was decided by you.') : undefined} />
      ) : (
        <>
          <div className="mx-bar">
            <span>{tn('{count} title', '{count} titles', queue.total)}</span>
            <Button size="sm" disabled={!sure.length} onClick={() => setTicked(new Set(sure.map(keyOf)))}>{t('Choose all sure ones')}</Button>
          </div>
          <p className="mx-keys">{t('Keys: J and K move down and up, A accepts the first suggestion, 1 to 6 accept that suggestion, L leaves the title as it is, X chooses it, U undoes.')}</p>
          <ul className="mx-list" ref={list} aria-label={t('Titles')}>
            {rows.map((row, i) => {
              const on = i === at, first = row.suggestions[0]
              return (
                <li key={keyOf(row)} className={'mx-item' + (on ? ' on' : '')}>
                  <div className="mx-row">
                    <button type="button" role="checkbox" aria-checked={ticked.has(keyOf(row))} className="mx-check" aria-label={t('Choose {title}', { title: row.title })} onClick={() => tick(row)}>
                      <span aria-hidden="true">{ticked.has(keyOf(row)) && <IconCheck size={16} />}</span>
                    </button>
                    <button type="button" className="mx-open" aria-expanded={on} onClick={() => setAt(on ? -1 : i)}>
                      <span className="mx-title"><bdi>{named(row)}</bdi> <span className="set-pill">{stateName(row.state)}</span></span>
                      <span className="mx-file" dir="ltr">{row.file}</span>
                      {first && <span className="mx-hint">{t('Suggested: {match}, {percent}% sure', { match: named(first), percent: num(Math.round(first.score)) })}</span>}
                    </button>
                  </div>
                  {on && <Detail row={row} busy={busy === keyOf(row)} accept={(c, fields) => void accept(row, c, fields)} leave={() => void leave(row)} wrong={() => void wrong(row)} renumber={() => setRenumber(row)} edit={() => setEditing(row)} reload={reload} />}
                </li>
              )
            })}
          </ul>
          {pages > 1 && (
            <nav className="mx-pager" aria-label={t('Pages')}>
              <Button size="sm" disabled={page <= 1} onClick={() => toPage(page - 1)}>{t('Previous')}</Button>
              <span role="status">{t('Page {n} of {total}', { n: num(page), total: num(pages) })}</span>
              <Button size="sm" disabled={page >= pages} onClick={() => toPage(page + 1)}>{t('Next')}</Button>
            </nav>
          )}
        </>
      )}
      {chosen.length > 0 && (
        <div className="mx-bar sticky" role="region" aria-label={t('The chosen titles')}>
          <span>{tn('{count} title chosen', '{count} titles chosen', chosen.length)}</span>
          <Button size="sm" variant="primary" busy={busy === 'group'} disabled={!firstChoices(chosen).length} onClick={() => void acceptChosen()}>{t('Accept their first suggestions')}</Button>
          <Button size="sm" disabled={!!busy} onClick={() => void leaveChosen()}>{t('Leave them as they are')}</Button>
          <Button size="sm" disabled={!!busy} onClick={() => setTogether(true)}>{t('Edit together')}</Button>
          <Button size="sm" variant="ghost" onClick={() => setTicked(new Set())}>{t('Choose none')}</Button>
        </div>
      )}
      {done && (
        <div className="mx-bar" role="status">
          <span><bdi>{done.words}</bdi></span>
          <Button size="sm" busy={busy === 'undo'} onClick={undo}>{t('Undo')}</Button>
        </div>
      )}
      {renumber && <Renumber show={renumber} close={() => setRenumber(null)} saved={reload} />}
      {editing && <Suspense fallback={null}><EditDetails itemId={editing.target === 'show' ? 'show-' + editing.id : editing.id} close={() => setEditing(null)} onChanged={reload} /></Suspense>}
      {together && <Together titles={chosen} close={() => setTogether(false)} done={(d) => { setDone(d); setTicked(new Set()); reload() }} />}
    </>
  )
}

// A title, opened: why it is here, its suggestions, a search of its own, and the ways to leave it.
function Detail({ row, busy, accept, leave, wrong, renumber, edit, reload }: { row: QueueRow; busy: boolean; accept: (c: MatchCandidate, fields?: string[]) => void; leave: () => void; wrong: () => void; renumber: () => void; edit: () => void; reload: () => void }) {
  const { http } = useSession()
  const [query, setQuery] = useState('')
  const [found, setFound] = useState<MatchCandidate[] | null>(null)
  const [looking, setLooking] = useState('')
  const [problem, setProblem] = useState('')
  const [preview, setPreview] = useState<{ of: MatchCandidate; is: MatchPreview; fields: Set<string> } | null>(null)

  const look = async (what: string, run: () => Promise<void>) => {
    setLooking(what); setProblem('')
    try { await run() } catch (e) { setProblem(why(e)) } finally { setLooking('') }
  }
  const search = (e: FormEvent) => {
    e.preventDefault()
    void look('search', async () => { setFound((await searchTitleMatches(http, row.target, row.id, { query: query.trim() })).results) })
  }
  const suggest = () => look('suggest', async () => { await suggestTitleMatches(http, row.target, row.id); reload() })
  const open = (c: MatchCandidate) => look('preview', async () => {
    const is = await previewTitleMatch(http, row.target, row.id, { source: c.source, id: c.id })
    setPreview({ of: c, is, fields: new Set(is.changes.filter((x) => x.apply).map((x) => x.field)) })
  })

  if (preview) {
    const { of, is, fields } = preview
    const flip = (field: string) => setPreview({ of, is, fields: new Set(fields.has(field) ? [...fields].filter((f) => f !== field) : [...fields, field]) })
    return (
      <div className="mx-detail">
        <h3>{t('What {match} would change', { match: named(of) })}</h3>
        {is.changes.length === 0 ? <p className="mx-hint">{t('Nothing would change.')}</p> : (
          <ul className="mx-changes">
            {is.changes.map((c) => (
              <li key={c.field} className="mx-change">
                <button type="button" role="checkbox" aria-checked={fields.has(c.field)} disabled={c.locked} className="mx-check" aria-label={t('Change {field}', { field: c.label })} onClick={() => flip(c.field)}>
                  <span aria-hidden="true">{fields.has(c.field) && <IconCheck size={16} />}</span>
                </button>
                <div><b>{c.label}</b>: {c.current && <><s><bdi>{c.current}</bdi></s> </>}<bdi>{c.incoming}</bdi>{c.note && <span className="mx-hint"> · {c.note}</span>}</div>
              </li>
            ))}
          </ul>
        )}
        <div className="mx-acts">
          <Button variant="primary" busy={busy} disabled={!fields.size} onClick={() => accept(of, [...fields])}>{t('Apply')}</Button>
          <Button onClick={() => setPreview(null)}>{t('Back to the results')}</Button>
        </div>
      </div>
    )
  }

  const shown = row.suggestions.slice(0, 6)
  return (
    <div className="mx-detail">
      {row.sourceLabel && <p className="mx-hint">{t('Matched with {source}, {percent}% sure.', { source: row.sourceLabel, percent: num(Math.round(row.confidence)) })}</p>}
      {row.reasons.length > 0 && <p className="mx-hint">{row.reasons.join(' · ')}</p>}
      <h3>{t('Suggestions')}</h3>
      {shown.length === 0 ? <p className="mx-hint">{t('None yet. Look for some, or search with your own words.')}</p> : (
        <ol className="mx-sugs">
          {shown.map((c, i) => <Candidate key={c.source + c.id} c={c} n={i + 1} busy={busy} use={() => accept(c)} see={() => void open(c)} />)}
        </ol>
      )}
      <form className="mx-form" onSubmit={search} noValidate>
        <Field label={t('Search with your own words')} hint={t('Left empty, it searches by the title’s own name.')}>
          <Input value={query} onChange={(e) => setQuery(e.target.value)} maxLength={200} />
        </Field>
        <Button type="submit" busy={looking === 'search'}>{t('Search')}</Button>
      </form>
      {problem && <div className="error" role="alert">{problem}</div>}
      {found && (found.length === 0 ? <p className="mx-hint" role="status">{t('Nothing was found.')}</p> : (
        <ol className="mx-sugs" aria-label={t('Search results')}>
          {found.map((c) => <Candidate key={c.source + c.id} c={c} busy={busy} use={() => accept(c)} see={() => void open(c)} />)}
        </ol>
      ))}
      <div className="mx-acts">
        <Button busy={looking === 'suggest'} onClick={() => void suggest()}>{t('Look for suggestions')}</Button>
        <Button disabled={busy} onClick={leave}>{keeps(row) ? t('Keep as it is') : t('Leave with no match')}</Button>
        {row.source && <Button disabled={busy} onClick={wrong}>{t('Wrong match')}</Button>}
        <Button onClick={edit}>{t('Edit details')}</Button>
        {row.target === 'show' && <Button onClick={renumber}>{t('Renumber episodes')}</Button>}
      </div>
    </div>
  )
}

function Candidate({ c, n, busy, use, see }: { c: MatchCandidate; n?: number; busy: boolean; use: () => void; see: () => void }) {
  return (
    <li className="mx-sug">
      {n !== undefined && <span className="mx-n" aria-hidden="true">{num(n)}</span>}
      <div>
        <b><bdi>{named(c)}</bdi></b> <span className="set-pill">{t('{percent}% sure', { percent: num(Math.round(c.score)) })}</span>
        <p>{[c.source, ...c.reasons].join(' · ')}</p>
        {c.overview && <p><bdi>{c.overview.length > 220 ? c.overview.slice(0, 220) + '…' : c.overview}</bdi></p>}
      </div>
      <Button size="sm" variant="primary" disabled={busy} onClick={use} aria-label={n === undefined ? t('Use {match}', { match: named(c) }) : t('Use suggestion {n}: {match}', { n: num(n), match: named(c) })}>{t('Use this')}</Button>
      <Button size="sm" onClick={see} aria-label={t('See what {match} would change', { match: named(c) })}>{t('See the changes')}</Button>
    </li>
  )
}

// Looking for suggestions for every title that needs a look. It goes on when the page is left, and is shown again on return.
function SuggestAll({ library, reload }: { library: string; reload: () => void }) {
  const { http } = useSession()
  const [run, setRun] = useState<SuggestRun | null>(null)
  const [busy, setBusy] = useState(false)
  const was = useRef(false)
  useEffect(() => {
    let live = true
    let timer = 0
    const ask = () => getSuggesting(http).then((r) => {
      if (!live) return
      setRun(r)
      if (was.current && !r.running) { reload(); toast(r.total === 0 ? t('They all have suggestions already') : tn('{count} title got suggestions', '{count} titles got suggestions', r.found)) }
      was.current = r.running
      if (r.running) timer = window.setTimeout(ask, 3000)
    }).catch(() => {})
    void ask()
    return () => { live = false; window.clearTimeout(timer) }
  }, [http, busy]) // eslint-disable-line react-hooks/exhaustive-deps
  const press = async (start: boolean) => {
    setBusy(true)
    try {
      const r = start ? await startSuggesting(http, library ? { library } : {}) : await stopSuggesting(http)
      if (start && !r.running && r.total === 0) toast(t('They all have suggestions already'))
      was.current = r.running
      setRun(r)
    } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  return (
    <div className="mx-bar">
      {run?.running ? (
        <>
          <span role="status">{run.total ? t('Looking for suggestions: {done} of {total}', { done: num(run.done), total: num(run.total) }) : t('Looking for suggestions…')}</span>
          <div className="app-task-bar"><Bar value={run.total ? (run.done / run.total) * 100 : undefined} label={t('Looking for suggestions')} /></div>
          <Button size="sm" busy={busy} onClick={() => void press(false)}>{t('Stop')}</Button>
        </>
      ) : (
        <>
          <span>{t('The server can look for suggestions for every title that needs a look.')}</span>
          <Button size="sm" busy={busy} onClick={() => void press(true)}>{t('Look for suggestions for all')}</Button>
        </>
      )}
    </div>
  )
}

// The same change to every chosen title, as one group that one undo takes back.
function Together({ titles, close, done }: { titles: QueueRow[]; close: () => void; done: (d: Done) => void }) {
  const { http } = useSession()
  const [addTags, setAddTags] = useState('')
  const [removeTags, setRemoveTags] = useState('')
  const [addGenres, setAddGenres] = useState('')
  const [removeGenres, setRemoveGenres] = useState('')
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const lists = { addTags: tagsOf(addTags), removeTags: tagsOf(removeTags), addGenres: tagsOf(addGenres), removeGenres: tagsOf(removeGenres) }
  const any = Object.values(lists).some((l) => l.length)
  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (busy || !any) return
    setBusy(true); setFailure('')
    try {
      const r = await bulkEditTitles(http, { titles: titles.map((x) => ({ target: x.target, id: x.id })), ...Object.fromEntries(Object.entries(lists).filter(([, l]) => l.length)) })
      if (r.failed.length) toast(tn('{count} title could not be changed', '{count} titles could not be changed', r.failed.length), { tone: 'warn' })
      done({ words: tn('{count} title changed', '{count} titles changed', r.done), batches: [r.batch] })
      close()
    } catch (err) { setFailure(why(err)); setBusy(false) }
  }
  const hint = t('With commas between.')
  return (
    <Dialog title={tn('Edit {count} title together', 'Edit {count} titles together', titles.length)} size="sm" onClose={close}>
      <form className="ui-dialog-form" noValidate onSubmit={(e) => void submit(e)}>
        <Field label={t('Add tags')} hint={hint}><Input value={addTags} onChange={(e) => setAddTags(e.target.value)} maxLength={400} /></Field>
        <Field label={t('Take tags away')} hint={hint}><Input value={removeTags} onChange={(e) => setRemoveTags(e.target.value)} maxLength={400} /></Field>
        <Field label={t('Add genres')} hint={hint}><Input value={addGenres} onChange={(e) => setAddGenres(e.target.value)} maxLength={400} /></Field>
        <Field label={t('Take genres away')} hint={hint}><Input value={removeGenres} onChange={(e) => setRemoveGenres(e.target.value)} maxLength={400} /></Field>
        {failure && <div className="error" role="alert">{failure}</div>}
        <div className="actions app-actions">
          <Button onClick={close}>{t('Cancel')}</Button>
          <Button type="submit" variant="primary" busy={busy} disabled={!any}>{t('Change them')}</Button>
        </div>
      </form>
    </Dialog>
  )
}
