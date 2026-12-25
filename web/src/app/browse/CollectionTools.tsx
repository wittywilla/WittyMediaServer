// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Over the server's Collections page and a collection's page: queueing all of one (the page's header plays it), making
// one, changing it, deleting it (asked first).

import { useEffect, useState } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { deleteCollection, exportCollection, getCollection, importCollection, queueCollection, type Collection, type CollectionFile } from '../api/client.generated'
import { pickFile, saveFile } from '../screens/files'
import { useMe, useSession } from '../session'
import { why } from '../words'
import CollectionDialog from './CollectionDialog'
import { CollectionOrder } from './CollectionOrder'
import { mayChange, mayCreate } from './model'
import './browse.css'

/** Without `id`, the list of collections (New collection); with it, that collection's Edit and Delete. */
export function CollectionTools({ id, onChanged, go }: { id?: string; onChanged: () => void; go: (to: string) => void }) {
  const { http } = useSession()
  const me = useMe()
  const [found, setFound] = useState<Collection | null>(null)
  const [open, setOpen] = useState(false)
  const [read, setRead] = useState(0)
  const [ordering, setOrdering] = useState(false)
  useEffect(() => {
    setFound(null)
    if (!id) return
    let on = true
    getCollection(http, id, { limit: 1 }).then((c) => { if (on) setFound(c.collection) }, () => {})
    return () => { on = false }
  }, [http, id, read])

  const remove = async (c: Collection) => {
    const lost = t('“{name}” is deleted for good. The titles in it stay in your libraries.', { name: c.name })
    if (!await ask({ title: t('Delete this collection?'), body: c.shared ? lost + ' ' + t('Everyone else loses it too.') : lost, confirm: t('Delete'), danger: true })) return
    try { await deleteCollection(http, c.id); go('/collections') } catch (e) { toast(why(e), { tone: 'danger' }) }
  }

  const queue = async (how: 'next' | 'end') => {
    try {
      await queueCollection(http, { collectionId: id!, how })
      toast(how === 'next' ? t('Plays next') : t('Added to the queue'), { tone: 'ok' })
    } catch (e) { toast(why(e), { tone: 'danger' }) }
  }

  const take = async (c: Collection) => {
    try {
      const url = URL.createObjectURL(new Blob([JSON.stringify(await exportCollection(http, c.id))], { type: 'application/json' }))
      saveFile(url, c.name.replace(/[\\/:*?"<>|]+/g, ' ').trim() + '.json')
      setTimeout(() => URL.revokeObjectURL(url), 60_000)
    } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const bring = async () => {
    const file = await pickFile(['.json', 'application/json'])
    if (!file) return
    const not = () => toast(t('That isn’t a collection file.'), { tone: 'danger' })
    let held: CollectionFile
    try { held = JSON.parse(await file.text()) as CollectionFile } catch { not(); return }
    if (held?.format !== 'witty-list-1') { not(); return }
    try {
      const { collection, read: got } = await importCollection(http, held)
      const away = got.missing.length + got.more
      if (!collection) { toast(t('None of its titles are on this server, so nothing was made.'), { tone: 'danger' }); return }
      toast(away ? t('Read in. {found} here, {away} not on this server.', { found: got.found, away }) : t('Read in.'), { tone: 'ok' })
      go('/collections/' + encodeURIComponent(collection.id))
    } catch (e) { toast(why(e), { tone: 'danger' }) }
  }

  const change = id ? mayChange(found, me) : mayCreate(me)
  if (!change && !found?.count) return null
  const byHand = !!found && change && found.kind === 'manual'
  return (
    <div className="br-tools br-own">
      {found && found.count > 0 && <>
        <Button size="sm" onClick={() => void queue('next')}>{t('Play next')}</Button>
        <Button size="sm" onClick={() => void queue('end')}>{t('Add to queue')}</Button>
      </>}
      {!id && change && <Button size="sm" onClick={() => void bring()}>{t('Read a file in')}</Button>}
      {!id && change && <Button size="sm" variant="primary" onClick={() => setOpen(true)}>{t('New collection')}</Button>}
      {byHand && found.count > 1 && <Button size="sm" onClick={() => setOrdering(true)}>{t('Put in order')}</Button>}
      {found && found.count > 0 && <Button size="sm" onClick={() => void take(found)}>{t('Save as a file')}</Button>}
      {id && found && change && <>
        <Button size="sm" onClick={() => setOpen(true)}>{t('Edit collection')}</Button>
        <Button size="sm" variant="ghost" onClick={() => void remove(found)}>{t('Delete')}</Button>
      </>}
      {ordering && id && <CollectionOrder id={id} onClose={() => setOrdering(false)} onSaved={() => { setOrdering(false); onChanged() }} />}
      {open && <CollectionDialog collection={found ?? undefined} onClose={() => setOpen(false)}
        onSaved={(c) => { setOpen(false); setRead((n) => n + 1); if (id) onChanged(); else go('/collections/' + encodeURIComponent(c.id)) }} />}
    </div>
  )
}
