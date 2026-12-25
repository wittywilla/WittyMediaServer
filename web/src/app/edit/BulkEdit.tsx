// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Changing the details of many titles at once (WEB-580, 581). They are chosen in the library's own grid (app/select).
// Only what is filled in changes.

import { useState } from 'react'
import { t, tn } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input, Select } from '../../ui/Field'
import { Dialog } from '../../ui/Overlay'
import { bulkEditTitles, type BulkEditInput, type BulkTitle } from '../api/client.generated'
import { useSession } from '../session'
import { Tick } from '../ui/parts'
import { why } from '../words'
import { AdminOnly, Tokens } from './common'
import { problemOf } from './rules.ts'

// Every field a bulk change can lock or unlock.
const LOCKABLE = ['title', 'sortTitle', 'year', 'overview', 'tagline', 'genres', 'tags', 'contentRating', 'rating', 'studios', 'network', 'director', 'edition', 'poster', 'backdrop', 'banner', 'logo']
// How many titles one request may name.
const MOST = 500

type Props = { titles: BulkTitle[]; close: () => void; done: (changed: number, failed: number, batches: string[]) => void }

export function BulkChange(props: Props) {
  return <AdminOnly heading={t('Edit many titles')} close={props.close}><Change {...props} /></AdminOnly>
}

function Change({ titles, close, done }: Props) {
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
  const badYear = problemOf('year', year) !== null
  const set = [...(year.trim() ? [{ name: 'year', value: year.trim() }] : []), ...(setRatingOn ? [{ name: 'contentRating', value: rating.trim() }] : [])]
  const nothing = !set.length && !addGenres.length && !removeGenres.length && !addTags.length && !removeTags.length && !lock
  // The server takes so many at a time; each part is its own group to undo. What was done is told even if a part fails.
  const apply = async () => {
    setBusy(true); setErr('')
    let changed = 0, failed = 0
    const batches: string[] = []
    try {
      for (let at = 0; at < titles.length; at += MOST) {
        const body: BulkEditInput = {
          titles: titles.slice(at, at + MOST), set, addGenres, removeGenres, addTags, removeTags,
          ...(lock === 'lock' ? { lock: LOCKABLE } : lock === 'unlock' ? { unlock: LOCKABLE } : {}),
        }
        const r = await bulkEditTitles(http, body)
        changed += r.done; failed += r.failed.length
        if (r.done) batches.push(r.batch)
      }
    } catch (e) {
      if (!batches.length) { setErr(why(e)); setBusy(false); return }
      failed = titles.length - changed
    }
    done(changed, failed, batches)
    close()
  }
  return (
    <Dialog title={tn('Edit {count} title', 'Edit {count} titles', titles.length)} onClose={close}
      description={t('Only what you fill in changes. What you change is locked on each title, so nothing changes it back.')}
      actions={<>
        <Button variant="ghost" onClick={close}>{t('Cancel')}</Button>
        <Button variant="primary" busy={busy} disabled={nothing || badYear} onClick={() => void apply()}>{tn('Change {count} title', 'Change {count} titles', titles.length)}</Button>
      </>}>
      <div className="te-stack">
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
        {err && <p className="error" role="alert">{err}</p>}
      </div>
    </Dialog>
  )
}
