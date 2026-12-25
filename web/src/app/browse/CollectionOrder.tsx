// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A collection's own order, such as the order a story is told in: moved by dragging or by the arrows.
import { useEffect, useState } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { getCollection, orderCollection, type Item } from '../api/client.generated'
import { useSession } from '../session'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'

/** What one call may name. */
const MOST = 2000

export function CollectionOrder({ id, onClose, onSaved }: { id: string; onClose: () => void; onSaved: () => void }) {
  const { http } = useSession()
  const [items, setItems] = useState<Item[] | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [drag, setDrag] = useState<number | null>(null)
  const [said, setSaid] = useState('')
  const [busy, setBusy] = useState(false)
  useEffect(() => {
    let on = true
    void (async () => {
      const all: Item[] = []
      for (let more = true; more && all.length < MOST;) {
        const got = await getCollection(http, id, { limit: 200, offset: all.length })
        all.push(...got.items)
        more = got.more && got.items.length > 0
      }
      if (on) setItems(all)
    })().catch((e: unknown) => { if (on) setFailed(e) })
    return () => { on = false }
  }, [http, id])
  const move = (from: number, to: number) => {
    if (!items || to < 0 || to >= items.length || from === to) return
    const next = [...items]
    const [one] = next.splice(from, 1)
    next.splice(to, 0, one!)
    setItems(next)
    setSaid(t('{title}: {place} of {count}', { title: one!.title, place: to + 1, count: next.length }))
  }
  const save = async () => {
    if (!items?.length) return
    setBusy(true)
    try { await orderCollection(http, id, { items: items.map((i) => i.id) }); onSaved() } catch (e) { toast(why(e), { tone: 'danger' }); setBusy(false) }
  }
  return (
    <Dialog title={t('Put in order')} size="md" onClose={onClose}
      actions={<><Button variant="ghost" onClick={onClose}>{t('Cancel')}</Button><Button variant="primary" busy={busy} disabled={!items?.length} onClick={() => void save()}>{t('Save')}</Button></>}>
      {!items ? (failed ? <LoadFailed what={t('This collection')} why={why(failed)} /> : <Spinner />) : (
        <ol className="br-order">
          {items.map((item, at) => (
            <li key={item.id} draggable onDragStart={() => setDrag(at)} onDragEnd={() => setDrag(null)}
              onDragOver={(e) => { e.preventDefault(); if (drag !== null && drag !== at) { move(drag, at); setDrag(at) } }}>
              <span className="br-order-at">{at + 1}</span>
              <span className="br-order-name"><bdi>{item.title}</bdi></span>
              <Button size="sm" variant="ghost" aria-disabled={at === 0} aria-label={t('Move {title} earlier', { title: item.title })} onClick={() => move(at, at - 1)}>↑</Button>
              <Button size="sm" variant="ghost" aria-disabled={at === items.length - 1} aria-label={t('Move {title} later', { title: item.title })} onClick={() => move(at, at + 1)}>↓</Button>
            </li>
          ))}
        </ol>
      )}
      <p className="sr-only" role="status">{said}</p>
    </Dialog>
  )
}
