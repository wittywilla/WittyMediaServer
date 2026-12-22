// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Changing many titles at once (WEB-580, 581): choose them from a library, say what changes, and undo it all in one go.
// Only what is filled in changes.

import { useEffect, useState } from 'react'
import { t, tn } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input, Select } from '../../ui/Field'
import { Dialog } from '../../ui/Overlay'
import { browseTitles, bulkEditTitles, type BulkEditInput, type BulkResult, type BulkTitle, type Item } from '../api/client.generated'
import { useReload } from '../forms'
import { useSession } from '../session'
import { LoadFailed, Spinner, Tick } from '../ui/parts'
import { why } from '../words'
import { AdminOnly, Tokens, undoBatches } from './common'
import { problemOf } from './rules.ts'

type Props = { libraryId: string; close: () => void; onChanged?: () => void }

// Every field a bulk change can lock or unlock.
const LOCKABLE = ['title', 'sortTitle', 'year', 'overview', 'tagline', 'genres', 'tags', 'contentRating', 'rating', 'studios', 'network', 'director', 'edition', 'poster', 'backdrop', 'banner', 'logo']
// How many titles one change may name.
const MOST = 500
const PAGE = 100

export function BulkEdit(props: Props) {
  return <AdminOnly heading={t('Edit many titles')} close={props.close}><Choose {...props} /></AdminOnly>
}

const named = (i: Item): BulkTitle => ({ target: i.kind === 'show' ? 'show' : 'item', id: i.id })

function Choose({ libraryId, close, onChanged }: Props) {
  const { http } = useSession()
  const [find, setFind] = useState('')
  const [chosen, setChosen] = useState<Map<string, BulkTitle>>(new Map())
  const [limit, setLimit] = useState(PAGE)
  const [editing, setEditing] = useState(false)
  const query = { library: libraryId, limit, ...(find.trim() ? { search: find.trim() } : {}) }
  const { value, failed, reload } = useReload(() => browseTitles(http, query))
  // Asked again once the words or the length have changed (the first time is useReload's own).
  useEffect(() => { reload() }, [find, limit, reload])
  if (editing) return <Change titles={[...chosen.values()]} back={() => setEditing(false)} close={close} onChanged={onChanged} />
  const items = value?.items ?? []
  const all = items.length > 0 && items.every((i) => chosen.has(i.id))
  const flip = (list: Item[], on: boolean) => setChosen((was) => {
    const next = new Map(was)
    for (const i of list) { if (!on) next.delete(i.id); else if (next.size < MOST) next.set(i.id, named(i)) }
    return next
  })
  return (
    <Dialog title={t('Choose titles to edit together')} size="wide" onClose={close}
      actions={<><Button variant="ghost" onClick={close}>{t('Cancel')}</Button>
        <Button variant="primary" disabled={!chosen.size} onClick={() => setEditing(true)}>{chosen.size ? tn('Edit {count} title', 'Edit {count} titles', chosen.size) : t('Edit together')}</Button></>}>
      <div className="te-stack">
        <Input type="search" aria-label={t('Find a title')} placeholder={t('Find a title')} value={find} onChange={(e) => { setFind(e.target.value); setLimit(PAGE) }} />
        {!value ? (failed ? <LoadFailed what={t('Titles')} why={why(failed)} retry={reload} /> : <Spinner />) : <>
          <Tick checked={all} onChange={(on) => flip(items, on)} title={t('All shown')} />
          <ul className="te-list te-pick" aria-label={t('Titles')}>
            {items.map((i) => (
              <li key={i.id}><label><input type="checkbox" checked={chosen.has(i.id)} onChange={(e) => flip([i], e.target.checked)} /> <bdi>{i.title}</bdi>{i.year ? <span className="muted"> · {i.year}</span> : null}</label></li>
            ))}
          </ul>
          <p role="status" className="muted">{t('{shown} of {total} titles', { shown: items.length, total: value.total })}</p>
          {items.length < value.total && limit < 1000 && <div className="te-row"><Button size="sm" onClick={() => setLimit(limit + PAGE)}>{t('Show more')}</Button></div>}
          {chosen.size >= MOST && <p className="muted">{t('At most {count} titles can be changed at once.', { count: MOST })}</p>}
        </>}
      </div>
    </Dialog>
  )
}

function Change({ titles, back, close, onChanged }: { titles: BulkTitle[]; back: () => void; close: () => void; onChanged?: () => void }) {
  const { http } = useSession()
  const [addGenres, setAddGenres] = useState<string[]>([])
  const [removeGenres, setRemoveGenres] = useState<string[]>([])
  const [addTags, setAddTags] = useState<string[]>([])
  const [removeTags, setRemoveTags] = useState<string[]>([])
  const [year, setYear] = useState('')
  const [setRatingOn, setRatingSet] = useState(false)
  const [rating, setRating] = useState('')
  const [lock, setLock] = useState('')
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  const [done, setDone] = useState<BulkResult | null>(null)
  const badYear = problemOf('year', year) !== null
  const set = [...(year.trim() ? [{ name: 'year', value: year.trim() }] : []), ...(setRatingOn ? [{ name: 'contentRating', value: rating.trim() }] : [])]
  const nothing = !set.length && !addGenres.length && !removeGenres.length && !addTags.length && !removeTags.length && !lock
  const apply = async () => {
    setBusy(true); setErr('')
    const body: BulkEditInput = {
      titles, set, addGenres, removeGenres, addTags, removeTags,
      ...(lock === 'lock' ? { lock: LOCKABLE } : lock === 'unlock' ? { unlock: LOCKABLE } : {}),
    }
    try { setDone(await bulkEditTitles(http, body)); onChanged?.() } catch (e) { setErr(why(e)) } finally { setBusy(false) }
  }
  return (
    <Dialog title={tn('Edit {count} title', 'Edit {count} titles', titles.length)} onClose={done ? close : back}
      description={done ? undefined : t('Only what you fill in changes. What you change is locked on each title, so nothing changes it back.')}
      actions={done ? <>
        <Button variant="ghost" onClick={() => void undoBatches(http, done.batch, () => { onChanged?.(); close() })}>{t('Undo all of it')}</Button>
        <Button variant="primary" autoFocus onClick={close}>{t('Done')}</Button>
      </> : <>
        <Button variant="ghost" onClick={back}>{t('Back')}</Button>
        <Button variant="primary" busy={busy} disabled={nothing || badYear} onClick={() => void apply()}>{tn('Change {count} title', 'Change {count} titles', titles.length)}</Button>
      </>}>
      <div className="te-stack">
        {done ? <>
          <p role="status">{tn('{count} title changed.', '{count} titles changed.', done.done)}</p>
          {done.failed.length > 0 && <><p role="alert">{tn('{count} couldn’t be changed:', '{count} couldn’t be changed:', done.failed.length)}</p><ul>{done.failed.map((f, i) => <li key={i}><bdi>{f}</bdi></li>)}</ul></>}
        </> : <>
          <Field label={t('Add genres')}><Tokens value={addGenres} onChange={setAddGenres} label={t('Add genres')} /></Field>
          <Field label={t('Take away genres')}><Tokens value={removeGenres} onChange={setRemoveGenres} label={t('Take away genres')} /></Field>
          <Field label={t('Add tags')}><Tokens value={addTags} onChange={setAddTags} label={t('Add tags')} /></Field>
          <Field label={t('Take away tags')}><Tokens value={removeTags} onChange={setRemoveTags} label={t('Take away tags')} /></Field>
          <Field label={t('Year')} error={badYear ? t('A year has four digits.') : undefined}><Input inputMode="numeric" maxLength={4} value={year} onChange={(e) => setYear(e.target.value)} /></Field>
          <Tick checked={setRatingOn} onChange={setRatingSet} title={t('Set the content rating')} />
          {setRatingOn && <Field label={t('Content rating')} hint={t('Empty takes the rating away.')}><Input value={rating} maxLength={20} onChange={(e) => setRating(e.target.value)} /></Field>}
          <Field label={t('Locks')}>
            <Select value={lock} onChange={(e) => setLock(e.target.value)} options={[{ value: '', label: t('Leave as they are') }, { value: 'lock', label: t('Lock every field') }, { value: 'unlock', label: t('Unlock every field') }]} />
          </Field>
        </>}
        {err && <p className="error" role="alert">{err}</p>}
      </div>
    </Dialog>
  )
}
