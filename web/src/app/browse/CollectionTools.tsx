// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Over the server's Collections page and a collection's page: making one, changing it, deleting it (asked first).

import { useEffect, useState } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { deleteCollection, getCollection, type Collection } from '../api/client.generated'
import { useMe, useSession } from '../session'
import { why } from '../words'
import CollectionDialog from './CollectionDialog'
import { mayChange, mayCreate } from './model'
import './browse.css'

/** Without `id`, the list of collections (New collection); with it, that collection's Edit and Delete. */
export function CollectionTools({ id, onChanged, go }: { id?: string; onChanged: () => void; go: (to: string) => void }) {
  const { http } = useSession()
  const me = useMe()
  const [found, setFound] = useState<Collection | null>(null)
  const [open, setOpen] = useState(false)
  const [read, setRead] = useState(0)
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

  if (id ? !mayChange(found, me) : !mayCreate(me)) return null
  return (
    <div className="br-tools">
      {!id && <Button size="sm" variant="primary" onClick={() => setOpen(true)}>{t('New collection')}</Button>}
      {id && found && <>
        <Button size="sm" onClick={() => setOpen(true)}>{t('Edit collection')}</Button>
        <Button size="sm" variant="ghost" onClick={() => void remove(found)}>{t('Delete')}</Button>
      </>}
      {open && <CollectionDialog collection={found ?? undefined} onClose={() => setOpen(false)}
        onSaved={(c) => { setOpen(false); setRead((n) => n + 1); if (id) onChanged(); else go('/collections/' + encodeURIComponent(c.id)) }} />}
    </div>
  )
}
