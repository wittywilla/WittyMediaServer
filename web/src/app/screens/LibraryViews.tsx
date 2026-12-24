// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Over a library's page: the person's saved views, and saving the filters now chosen as one.

import { useState, type FormEvent } from 'react'
import { t } from '../../i18n'
import { Button, LinkButton } from '../../ui/Button'
import { Chip, Chips } from '../../ui/Choice'
import { Field, Input, Select, Switch } from '../../ui/Field'
import { ask, Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { deleteSavedView, listSavedViews, saveView, type SavedView, type ViewFilter } from '../api/client.generated'
import { useReload } from '../forms'
import { useSession } from '../session'
import { why } from '../words'
import './screens.css'

// The parts of a library's address that are filters (ViewFilter).
const KEYS: (keyof ViewFilter)[] = ['genre', 'decade', 'year', 'content', 'resolution', 'watched', 'studio', 'network', 'tag', 'audio', 'subtitle', 'audioFormat', 'edition', 'series', 'kind', 'service', 'reading', 'format', 'minRating', 'within', 'sort', 'desc']

// The day already chosen stays when the month is chosen after it, where that month has it.
const keptDay = (month: string, day: string) => (!month || Number(day) <= new Date(Date.UTC(2024, Number(month), 0)).getUTCDate() ? day : '')

// A day of the year for a season: its month and day, as MM-DD. Empty until both are chosen.
function DayOfYear({ label, value, onChange }: { label: string; value: [string, string]; onChange: (v: [string, string]) => void }) {
  const two = (n: number) => String(n).padStart(2, '0')
  const month = new Intl.DateTimeFormat(document.documentElement.lang || undefined, { month: 'long', timeZone: 'UTC' })
  const months = Array.from({ length: 12 }, (_, i) => ({ value: two(i + 1), label: month.format(Date.UTC(2024, i, 1)) }))
  // 2024 was a leap year, so the 29th of February can be chosen.
  const days = Array.from({ length: value[0] ? new Date(Date.UTC(2024, Number(value[0]), 0)).getUTCDate() : 31 }, (_, i) => ({ value: two(i + 1), label: String(i + 1) }))
  return (
    <div className="screen-bar" role="group" aria-label={label}>
      <span aria-hidden="true">{label}</span>
      <Select inputSize="sm" aria-label={t('Day')} value={value[1]} onChange={(e) => onChange([value[0], e.target.value])} options={[{ value: '', label: t('Day') }, ...days]} />
      <Select inputSize="sm" aria-label={t('Month')} value={value[0]} onChange={(e) => onChange([e.target.value, keptDay(e.target.value, value[1])])} options={[{ value: '', label: t('Month') }, ...months]} />
    </div>
  )
}

export function LibraryViews({ library, search, go }: { library: string; search: string; go: (to: string) => void }) {
  const { http } = useSession()
  const views = useReload(() => listSavedViews(http))
  const [saving, setSaving] = useState(false)
  const [name, setName] = useState('')
  const [pinned, setPinned] = useState(false)
  const [failure, setFailure] = useState('')
  const [seasonal, setSeasonal] = useState(false)
  const [from, setFrom] = useState<[string, string]>(['', ''])
  const [to, setTo] = useState<[string, string]>(['', ''])
  const query = new URLSearchParams(search)
  const filter: ViewFilter = {}
  for (const k of KEYS) { const v = query.get(k); if (v) filter[k] = v }
  const mine = (views.value?.views ?? []).filter((v) => v.libraryId === library)
  const save = async (e: FormEvent) => {
    e.preventDefault()
    if (!name.trim()) { setFailure(t('Give it a name.')); return }
    const season = pinned && seasonal
    if (season && !(from[0] && from[1] && to[0] && to[1])) { setFailure(t('Choose the first and the last day.')); return }
    const days = season ? { seasonFrom: from.join('-'), seasonTo: to.join('-') } : {}
    try { await saveView(http, { name: name.trim(), libraryId: library, filter, pinned, ...days }); setSaving(false); setName(''); views.reload() } catch (x) { setFailure(why(x)) }
  }
  const remove = async (v: SavedView) => {
    if (!await ask({ title: t('Delete this view?'), body: t('“{name}” is forgotten. No titles are touched.', { name: v.name }), confirm: t('Delete'), danger: true })) return
    try { await deleteSavedView(http, v.id); views.reload() } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  // A link the server wrote is a path of this app; anything else is not followed.
  const open = (link: string) => { if (link.startsWith('/') && !link.startsWith('//')) go(link) }
  const filtered = Object.keys(filter).length > 0
  return (
    <div className="screen-bar">
      {mine.length > 0 && <Chips label={t('Saved views')}>{mine.map((v) => <Chip key={v.id} onClick={() => open(v.link)} onRemove={() => void remove(v)} removeLabel={t('Delete {name}', { name: v.name })}>{v.name}</Chip>)}</Chips>}
      {filtered && <Button size="sm" onClick={() => { setFailure(''); setSaving(true) }}>{t('Save this view')}</Button>}
      {filtered && <LinkButton size="sm" variant="ghost" to={'/library/' + encodeURIComponent(library) + '?tab=titles'}>{t('Clear filters')}</LinkButton>}
      {saving && (
        <Dialog title={t('Save this view')} size="sm" onClose={() => setSaving(false)} description={t('It’s yours alone.')}
          actions={<><Button variant="ghost" onClick={() => setSaving(false)}>{t('Cancel')}</Button><Button variant="primary" type="submit" form="screen-view">{t('Save')}</Button></>}>
          <form id="screen-view" className="ui-dialog-form" onSubmit={(e) => void save(e)}>
            <Field label={t('Name')} required error={failure || undefined}><Input value={name} onChange={(e) => setName(e.target.value)} autoFocus /></Field>
            <div className="screen-bar"><span aria-hidden="true">{t('Show it on Home')}</span><Switch label={t('Show it on Home')} checked={pinned} onChange={setPinned} /></div>
            {pinned && <div className="screen-bar"><span aria-hidden="true">{t('Only for part of each year')}</span><Switch label={t('Only for part of each year')} checked={seasonal} onChange={setSeasonal} /></div>}
            {pinned && seasonal && <><DayOfYear label={t('From')} value={from} onChange={setFrom} /><DayOfYear label={t('To')} value={to} onChange={setTo} /></>}
          </form>
        </Dialog>
      )}
    </div>
  )
}
