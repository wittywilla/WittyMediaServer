// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Over a library's page: the person's saved views, saving the filters now chosen as one, and, for administrators, the
// way to the matches that need a look.

import { useState, type FormEvent } from 'react'
import { num, t } from '../../i18n'
import { Button, LinkButton } from '../../ui/Button'
import { Chip, Chips } from '../../ui/Choice'
import { Field, Input, Switch } from '../../ui/Field'
import { ask, Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { deleteSavedView, getMatchQueue, listSavedViews, saveView, type SavedView, type ViewFilter } from '../api/client.generated'
import { useReload } from '../forms'
import { useMe, useSession } from '../session'
import { why } from '../words'
import './screens.css'

// The parts of a library's address that are filters (ViewFilter).
const KEYS: (keyof ViewFilter)[] = ['genre', 'decade', 'year', 'content', 'resolution', 'watched', 'studio', 'network', 'tag', 'audio', 'subtitle', 'audioFormat', 'edition', 'series', 'kind', 'service', 'reading', 'format', 'minRating', 'sort', 'desc']

export function LibraryViews({ library, search, go }: { library: string; search: string; go: (to: string) => void }) {
  const { http } = useSession()
  const me = useMe()
  const views = useReload(() => listSavedViews(http))
  const admin = me?.role === 'admin'
  const queue = useReload(async () => (admin ? (await getMatchQueue(http, { library, limit: 1 })).counts.find((c) => c.state === 'review')?.count ?? 0 : 0))
  const waiting = queue.value ?? 0
  const [saving, setSaving] = useState(false)
  const [name, setName] = useState('')
  const [pinned, setPinned] = useState(false)
  const [failure, setFailure] = useState('')
  const query = new URLSearchParams(search)
  const filter: ViewFilter = {}
  for (const k of KEYS) { const v = query.get(k); if (v) filter[k] = v }
  const mine = (views.value?.views ?? []).filter((v) => v.libraryId === library)
  const save = async (e: FormEvent) => {
    e.preventDefault()
    if (!name.trim()) { setFailure(t('Give it a name.')); return }
    try { await saveView(http, { name: name.trim(), libraryId: library, filter, pinned }); setSaving(false); setName(''); views.reload() } catch (x) { setFailure(why(x)) }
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
      {me?.role === 'admin' && <LinkButton size="sm" variant="ghost" to={'/settings/matches?library=' + encodeURIComponent(library)}>{t('Fix matches')}{waiting > 0 && <span className="pill">{num(waiting)}</span>}</LinkButton>}
      {saving && (
        <Dialog title={t('Save this view')} size="sm" onClose={() => setSaving(false)} description={t('It’s yours alone.')}
          actions={<><Button variant="ghost" onClick={() => setSaving(false)}>{t('Cancel')}</Button><Button variant="primary" type="submit" form="screen-view">{t('Save')}</Button></>}>
          <form id="screen-view" className="ui-dialog-form" onSubmit={(e) => void save(e)}>
            <Field label={t('Name')} required error={failure || undefined}><Input value={name} onChange={(e) => setName(e.target.value)} autoFocus /></Field>
            <div className="screen-bar"><span aria-hidden="true">{t('Pin it')}</span><Switch label={t('Pin it')} checked={pinned} onChange={setPinned} /></div>
          </form>
        </Dialog>
      )}
    </div>
  )
}
