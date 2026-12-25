// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Over the server's Collections page and a collection's page: queueing all of one (the page's header plays it), making
// one, changing it, deleting it (asked first).

import { useEffect, useRef, useState } from 'react'
import { t } from '../../i18n'
import { offerTitleActions, type OwnAction } from '../../sdui/render/detailActions'
import { Button } from '../../ui/Button'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { deleteCollection, exportCollection, getCollection, importCollection, queueCollection, type Collection, type CollectionFile } from '../api/client.generated'
import { pickFile, saveFile } from '../screens/files'
import { useMe, useSession } from '../session'
import { onQueue } from '../music/queueVersion'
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
      await onQueue(http, (q) => queueCollection(http, { collectionId: id!, how }, q))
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
  // A collection's own page: these are in its "…" beside Play, as a title's are, with Delete last.
  const acts = useRef({ queue, take, remove })
  acts.current = { queue, take, remove }
  const count = found?.count ?? 0, byHand = found?.kind === 'manual'
  const mine = !!found && change
  useEffect(() => {
    if (!id || !found) return
    const list: OwnAction[] = []
    if (count > 0) {
      list.push({ key: 'collection-next', label: t('Play next'), onSelect: () => void acts.current.queue('next') })
      list.push({ key: 'collection-end', label: t('Add to queue'), onSelect: () => void acts.current.queue('end') })
    }
    if (mine && byHand && count > 1) list.push({ key: 'collection-order', label: t('Put in order'), dialog: true, onSelect: () => setOrdering(true) })
    if (count > 0) list.push({ key: 'collection-file', label: t('Save as a file'), onSelect: () => void acts.current.take(found) })
    if (mine) {
      list.push({ key: 'collection-edit', label: t('Edit collection'), dialog: true, onSelect: () => setOpen(true) })
      list.push({ key: 'collection-delete', label: t('Delete'), danger: true, dialog: true, onSelect: () => void acts.current.remove(found) })
    }
    offerTitleActions('collection', list)
    return () => offerTitleActions('collection', [])
  }, [id, found, count, byHand, mine])
  if (!id && !change) return null
  return (
    <div className={id ? undefined : 'br-tools br-own'}>
      {!id && <Button size="sm" onClick={() => void bring()}>{t('Read a file in')}</Button>}
      {!id && <Button size="sm" variant="primary" onClick={() => setOpen(true)}>{t('New collection')}</Button>}
      {ordering && id && <CollectionOrder id={id} onClose={() => setOrdering(false)} onSaved={() => { setOrdering(false); onChanged() }} />}
      {open && <CollectionDialog collection={found ?? undefined} onClose={() => setOpen(false)}
        onSaved={(c) => { setOpen(false); setRead((n) => n + 1); if (id) onChanged(); else go('/collections/' + encodeURIComponent(c.id)) }} />}
    </div>
  )
}
