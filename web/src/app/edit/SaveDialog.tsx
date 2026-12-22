// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Save to (WEB-651): Watch later and the account's own collections, with a new one made in place. An owner or an
// administrator may delete a collection here, after being told what goes.

import { useState, type FormEvent } from 'react'
import { t } from '../../i18n'
import { IconTrash } from '../../icons'
import { Button, IconButton } from '../../ui/Button'
import { Input } from '../../ui/Field'
import { ask, Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import {
  addToCollection, addToWatchLater, createCollection, deleteCollection, listCollections, listCollectionsHolding,
  removeFromCollection, removeFromWatchLater, type Collection, type CollectionTitles,
} from '../api/client.generated'
import { useReload } from '../forms'
import { useMe, useSession } from '../session'
import { LoadFailed, Spinner, Tick } from '../ui/parts'
import { why } from '../words'
import { Refused } from './common'
import { mayDeleteCollection, mayMakeCollection, maySave, prefixedShow } from './rules.ts'

export function SaveDialog(props: { itemId: string; close: () => void; onChanged?: () => void }) {
  if (!maySave(useMe())) return <Refused heading={t('Save to')} close={props.close} text={t('This profile can’t save titles.')} />
  return <Lists {...props} />
}

function Lists({ itemId, close, onChanged }: { itemId: string; close: () => void; onChanged?: () => void }) {
  const { http } = useSession()
  const me = useMe()
  const show = prefixedShow(itemId)
  const titles: CollectionTitles = show ? { shows: [show] } : { items: [itemId] }
  const { value, failed, reload } = useReload(async () => {
    const [all, holding] = await Promise.all([listCollections(http), listCollectionsHolding(http, show ? { show } : { item: itemId })])
    return { lists: all.collections.filter((c) => c.mine && c.kind !== 'smart'), holding: holding.ids }
  })
  const [name, setName] = useState('')
  const [busy, setBusy] = useState(false)
  const run = async (what: () => Promise<unknown>) => {
    setBusy(true)
    try { await what(); onChanged?.() } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false); reload() }
  }
  const later = value?.lists.find((c) => c.system === 'watchlater')
  const inLater = !!later && !!value?.holding.includes(later.id)
  const toggle = (c: Collection, on: boolean) => run(() => (c.system === 'watchlater'
    ? (on ? addToWatchLater(http, titles) : removeFromWatchLater(http, titles))
    : (on ? addToCollection(http, c.id, titles) : removeFromCollection(http, c.id, titles))))
  const make = (e: FormEvent) => {
    e.preventDefault()
    if (!name.trim() || busy) return
    void run(async () => {
      const c = await createCollection(http, { name: name.trim(), kind: 'manual' })
      await addToCollection(http, c.id, titles)
      setName('')
    })
  }
  const remove = async (c: Collection) => {
    if (!await ask({ title: t('Delete “{name}”?', { name: c.name }), body: t('The collection “{name}” is deleted. The titles in it stay in their libraries. This can’t be undone.', { name: c.name }), confirm: t('Delete'), danger: true })) return
    await run(() => deleteCollection(http, c.id))
  }
  return (
    <Dialog title={t('Save to')} onClose={close} actions={<Button variant="primary" onClick={close}>{t('Done')}</Button>}>
      <div className="te-stack">
        {!value ? (failed ? <LoadFailed what={t('Collections')} why={why(failed)} retry={reload} /> : <Spinner />) : <>
          {!later && <Tick checked={false} onChange={() => void run(() => addToWatchLater(http, titles))} title={t('Watch later')} />}
          <ul className="te-list te-pick" aria-label={t('Your lists')}>
            {later && <li><div className="te-grow"><Tick checked={inLater} onChange={(on) => void toggle(later, on)} title={t('Watch later')} /></div></li>}
            {value.lists.filter((c) => c !== later).map((c) => (
              <li key={c.id}>
                <div className="te-grow"><Tick checked={value.holding.includes(c.id)} onChange={(on) => void toggle(c, on)} title={c.name} /></div>
                {mayDeleteCollection(me, c) && <IconButton size="sm" label={t('Delete {name}', { name: c.name })} disabled={busy} onClick={() => void remove(c)}><IconTrash size={16} /></IconButton>}
              </li>
            ))}
          </ul>
        </>}
        {mayMakeCollection(me) && (
          <form className="te-row" onSubmit={make}>
            <Input aria-label={t('New collection’s name')} placeholder={t('New collection')} maxLength={200} value={name} onChange={(e) => setName(e.target.value)} />
            <Button type="submit" busy={busy} disabled={!name.trim()}>{t('Add')}</Button>
          </form>
        )}
      </div>
    </Dialog>
  )
}
