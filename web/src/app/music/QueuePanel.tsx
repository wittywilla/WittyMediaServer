// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The play queue: what comes, in order, to move, take out or jump to; and the queues this profile has elsewhere.
import { useEffect, useRef, useState } from 'react'
import { t, tn } from '../../i18n'
import { IconClose, IconGrip, IconMore } from '../../icons'
import { IconButton } from '../../ui/Button'
import { Menu, type MenuEntry } from '../../ui/Menu'
import { toast } from '../../ui/Toast'
import {
  listQueues, moveInQueue, removeFromQueue, startQueue, type QueueEntry, type QueueSummary,
} from '../api/client.generated'
import type { Http } from '../api/http'
import { clock } from '../player/media'
import { Spinner } from '../ui/parts'
import { why } from '../words'
import { Cover, coverUrl } from './cover'
import { afterCurrent, movedTo } from './model'
import type { Engine } from './useEngine'

/** "N songs to come · time", one text to translate. */
function toCome(rest: QueueEntry[]) {
  return tn('{count} song to come · {time}', '{count} songs to come · {time}', rest.length, { time: clock(rest.reduce((a, x) => a + x.runtimeMs, 0) / 1000) })
}

export function QueuePanel({ http, engine, tv, close }: { http: Http; engine: Engine; tv: boolean; close: () => void }) {
  const { store } = engine
  const q = store.queue
  const [dragged, setDragged] = useState('')
  const [said, setSaid] = useState('')
  const box = useRef<HTMLElement>(null)
  // Opened with a remote, the list is where the remote goes on.
  const has = !!q?.items.length
  useEffect(() => { if (tv && has) box.current?.querySelector<HTMLElement>('.mu-entry')?.focus({ preventScroll: true }) }, [tv, has])
  const [elsewhere, setElsewhere] = useState<QueueSummary[] | null>(null)

  const run = async (work: () => Promise<unknown>) => {
    try { await work() } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const move = (e: QueueEntry, place: (at: number) => number) => run(async () => {
    await store.change(async (version, now) => {
      const at = now.items.findIndex((x) => x.entryId === e.entryId)
      const to = movedTo(now, e.entryId, place(at))
      if (at < 0 || to === null) return
      store.take(await moveInQueue(http, e.entryId, { index: to }, { version }))
      setSaid(t('{title} is now number {n}', { title: e.title, n: to + 1 }))
    })
    engine.settle()
  })
  const remove = (e: QueueEntry) => run(async () => {
    // Its row goes: the keys carry on at the one that takes its place.
    const rows = [...(box.current?.querySelectorAll<HTMLElement>('.mu-entry') ?? [])]
    const at = rows.findIndex((r) => r.dataset.entry === e.entryId)
    await store.change(async (version) => store.take(await removeFromQueue(http, e.entryId, { version })))
    setSaid(t('Removed {title}', { title: e.title }))
    engine.settle()
    ;(rows[at + 1] ?? rows[at - 1])?.focus({ preventScroll: true })
  })
  const clear = () => run(async () => {
    await store.change(async (version) => store.take(await startQueue(http, { items: [] }, { version })))
    setSaid(t('The queue is empty'))
    engine.settle()
  })
  const others = () => run(async () => setElsewhere((await listQueues(http)).queues))
  const take = (from: string) => run(async () => {
    await store.change(async (version) => store.take(await startQueue(http, { from }, { version })))
    setElsewhere(null)
    engine.settle(true)
  })

  const here = q ? q.items.findIndex((x) => x.entryId === q.current) : -1
  const row = (e: QueueEntry, i: number) => {
    const next = here >= 0 && i > here + 1
    const items: MenuEntry[] = [
      ...(here >= 0 && i !== here && i !== here + 1 ? [{ key: 'next', label: t('Play next'), onSelect: () => void move(e, () => afterCurrent(q!, e.entryId)) }] : []),
      ...(here < 0 ? i > 0 : next) ? [{ key: 'up', label: t('Move up'), onSelect: () => void move(e, (at) => at - 1) }] : [],
      ...(i !== here && i < q!.items.length - 1 ? [{ key: 'down', label: t('Move down'), onSelect: () => void move(e, (at) => at + 1) }] : []),
      { key: 'remove', label: t('Remove from the queue'), onSelect: () => void remove(e) },
    ]
    return (
      <li key={e.entryId} aria-current={i === here ? 'true' : undefined} draggable
        data-dragged={dragged === e.entryId ? '' : undefined}
        onDragStart={(ev) => { setDragged(e.entryId); ev.dataTransfer.effectAllowed = 'move'; ev.dataTransfer.setData('text/plain', e.title) }}
        onDragEnd={() => setDragged('')}
        onDragOver={(ev) => { if (dragged) ev.preventDefault() }}
        onDrop={(ev) => { ev.preventDefault(); const one = q!.items.find((x) => x.entryId === dragged); setDragged(''); if (one) void move(one, () => i) }}>
        <span className="mu-grip" aria-hidden="true"><IconGrip /></span>
        <button type="button" className="mu-entry" data-entry={e.entryId} onClick={() => void engine.jump(e)} aria-label={t('Play {title}', { title: e.title })}>
          <Cover src={e.picture ? coverUrl(e.picture, { w: 96 }) : undefined} title={e.title} lazy />
          <span className="mu-words"><bdi className="mu-title">{e.title}</bdi>{e.subtitle && <bdi className="mu-sub">{e.subtitle}</bdi>}</span>
          <span className="mu-len">{e.runtimeMs ? clock(e.runtimeMs / 1000) : ''}</span>
        </button>
        <Menu label={t('More for {title}', { title: e.title })} items={items} trigger={(p) => <IconButton {...p} label={t('More for {title}', { title: e.title })} hideTip className="mu-row-more"><IconMore /></IconButton>} />
      </li>
    )
  }
  const rows = (from: number, to: number, label: string) => q && to > from && <ol className="mu-queue" aria-label={label}>{q.items.slice(from, to).map((e, k) => row(e, from + k))}</ol>
  return (
    <section className="mu-panel" aria-label={t('Queue')} ref={box}>
      <header className="mu-panel-head">
        <h2>{t('Queue')}</h2>
        {!!q?.items.length && <button type="button" className="btn ghost" onClick={() => void clear()}>{t('Clear')}</button>}
        <IconButton label={t('Hide the queue')} hideTip onClick={close}><IconClose /></IconButton>
      </header>
      <p className="sr-only" role="status">{said}</p>
      {!q ? (store.failed ? <p role="alert">{why(store.failed)}</p> : <Spinner />) : !q.items.length ? <p className="mu-none">{t('Nothing is queued.')}</p> : (
        <>
          {here >= 0 && <><h3>{t('Now playing')}</h3>{rows(here, here + 1, t('Now playing'))}</>}
          {here < q.items.length - 1 && <><h3>{t('Next up')} <small><bdi>{toCome(q.items.slice(here + 1))}</bdi></small></h3>{rows(here + 1, q.items.length, t('Next up'))}</>}
          {/* What came before stays within reach, folded away. */}
          {here > 0 && <details className="mu-before"><summary>{t('Earlier in the queue')} <small><bdi>{tn('{count} song', '{count} songs', here)}</bdi></small></summary>{rows(0, here, t('Earlier in the queue'))}</details>}
        </>
      )}
      <div className="mu-elsewhere">
        <button type="button" className="btn" aria-expanded={!!elsewhere} onClick={() => (elsewhere ? setElsewhere(null) : void others())}>{t('Carry on from another device')}</button>
        {elsewhere && (elsewhere.length ? (
          <ul>
            {elsewhere.map((o) => <li key={o.sessionId}><button type="button" className="btn ghost" onClick={() => void take(o.sessionId)}>
              <bdi>{o.deviceName}</bdi>{o.current && <> · <bdi>{o.current.title}</bdi></>}
            </button></li>)}
          </ul>
        ) : <p className="mu-none" role="status">{t('No other device has a queue.')}</p>)}
      </div>
    </section>
  )
}
