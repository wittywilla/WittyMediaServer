// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Arranging a library's categories (WEB-582): rename, hide, merge and reorder. They are worked out from genres, so only
// these changes are kept, and Start again forgets them.

import { useState } from 'react'
import { num, t, tn } from '../../i18n'
import { IconDown, IconUp } from '../../icons'
import { Button, IconButton } from '../../ui/Button'
import { Input, Select } from '../../ui/Field'
import { ask, Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { arrangeCategories, getBrowseShelves, resetCategories, type CategoryArrangement, type CategoryList } from '../api/client.generated'
import { useReload } from '../forms'
import { useSession } from '../session'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { AdminOnly } from './common'

type Props = { libraryId: string; close: () => void; onChanged?: () => void }

export function CategoryEditor(props: Props) {
  return <AdminOnly heading={t('Categories')} close={props.close}><Editor {...props} /></AdminOnly>
}

function Editor({ libraryId, close, onChanged }: Props) {
  const { http } = useSession()
  const { value, failed, reload, set } = useReload<CategoryList>(() => getBrowseShelves(http, { library: libraryId, hidden: true }))
  const [busy, setBusy] = useState(false)
  const list = value?.categories
  const send = async (what: () => Promise<CategoryList>) => {
    setBusy(true)
    try { set(await what()); onChanged?.() } catch (e) { toast(why(e), { tone: 'danger' }); reload() } finally { setBusy(false) }
  }
  const change = (body: CategoryArrangement) => send(() => arrangeCategories(http, libraryId, body))
  const move = (i: number, by: number) => {
    if (!list) return
    const order = list.map((c) => c.key)
    const [k] = order.splice(i, 1)
    order.splice(i + by, 0, k)
    void change({ order })
  }
  const reset = async () => {
    if (!await ask({ title: t('Start again?'), body: t('Every rename, merge, hidden category and order you set for this library is forgotten. The titles keep their genres. This can’t be undone.'), confirm: t('Start again'), danger: true })) return
    await send(() => resetCategories(http, libraryId))
  }
  return (
    <Dialog title={t('Categories')} size="wide" onClose={close}
      description={t('Made from the genres of what’s in this library. Changes here are for this library alone.')}
      actions={<>
        <Button variant="ghost" disabled={busy || !list} onClick={() => void reset()}>{t('Start again')}</Button>
        <Button variant="primary" onClick={close}>{t('Done')}</Button>
      </>}>
      {!list ? (failed ? <LoadFailed what={t('Categories')} why={why(failed)} retry={reload} /> : <Spinner />)
        : list.length === 0 ? <p className="muted">{t('There are no genres here yet. They come from matching titles.')}</p> : (
          <ol className="te-list te-pick">
            {list.map((c, i) => (
              <li key={c.key}>
                <IconButton size="sm" hideTip disabled={busy || i === 0} label={t('Move {name} up', { name: c.name })} onClick={() => move(i, -1)}><IconUp /></IconButton>
                <IconButton size="sm" hideTip disabled={busy || i === list.length - 1} label={t('Move {name} down', { name: c.name })} onClick={() => move(i, 1)}><IconDown /></IconButton>
                <Input key={c.name} className="te-grow" aria-label={t('Name of {name}', { name: c.name })} defaultValue={c.name} maxLength={60}
                  onKeyDown={(e) => { if (e.key === 'Enter') e.currentTarget.blur() }}
                  onBlur={(e) => { const v = e.target.value.trim(); if (v !== c.name) void change({ changes: [{ key: c.key, name: v }] }) }} />
                <span className="muted">{num(c.count)}</span>
                <Select aria-label={t('Merge {name} into another category', { name: c.name })} value="" disabled={busy} onChange={(e) => { if (e.target.value) void change({ changes: [{ key: c.key, mergeInto: e.target.value }] }) }}>
                  <option value="">{t('Merge into…')}</option>
                  {list.filter((o) => o.key !== c.key).map((o) => <option key={o.key} value={o.key}>{o.name}</option>)}
                </Select>
                {c.merged.length > 0 && <Button size="sm" variant="ghost" disabled={busy} onClick={() => void change({ changes: c.merged.map((k) => ({ key: k, mergeInto: '' })) })}>{tn('Split {count} back out', 'Split {count} back out', c.merged.length)}</Button>}
                <Button size="sm" aria-pressed={c.hidden} disabled={busy} onClick={() => void change({ changes: [{ key: c.key, hidden: !c.hidden }] })} aria-label={t('Hide {name}', { name: c.name })}>{c.hidden ? t('Hidden') : t('Hide')}</Button>
              </li>
            ))}
          </ol>
        )}
    </Dialog>
  )
}
