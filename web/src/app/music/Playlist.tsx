// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Putting songs on one of one's own playlists, or on a new one.
import { useEffect, useState, type FormEvent } from 'react'
import { t, tn } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input } from '../../ui/Field'
import { Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { addToCollection, createCollection, listCollections, type Collection } from '../api/client.generated'
import type { Http } from '../api/http'
import { Spinner } from '../ui/parts'
import { why } from '../words'

export function AddToPlaylist({ http, items, close }: { http: Http; items: string[]; close: () => void }) {
  const [lists, setLists] = useState<Collection[] | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [name, setName] = useState('')
  const [busy, setBusy] = useState(false)
  useEffect(() => { listCollections(http).then((l) => setLists(l.collections.filter((c) => c.mine && c.kind === 'manual' && !c.system)), setFailed) }, [http])
  const add = async (id: () => Promise<string>) => {
    setBusy(true); setFailed(null)
    try {
      const got = await addToCollection(http, await id(), { items: [...new Set(items)] })
      toast(tn('Added {n} title', 'Added {n} titles', got.added), { tone: 'ok' })
      close()
    } catch (e) { setFailed(e); setBusy(false) }
  }
  const create = (e: FormEvent) => {
    e.preventDefault()
    if (name.trim()) void add(async () => (await createCollection(http, { name: name.trim(), kind: 'manual' })).id)
  }
  return (
    <Dialog title={t('Add to a playlist')} onClose={close} size="sm">
      {!!failed && <p className="error" role="alert">{why(failed)}</p>}
      {!lists ? (!failed && <Spinner />) : (
        <ul className="mu-lists">
          {lists.map((l) => <li key={l.id}><Button variant="ghost" disabled={busy} onClick={() => void add(async () => l.id)}><bdi>{l.name}</bdi></Button></li>)}
        </ul>
      )}
      <form className="mu-new" onSubmit={create}>
        <Field label={t('New playlist')}><Input value={name} maxLength={200} onChange={(e) => setName(e.target.value)} /></Field>
        <Button type="submit" variant="primary" disabled={busy || !name.trim()}>{t('Make it')}</Button>
      </form>
    </Dialog>
  )
}
