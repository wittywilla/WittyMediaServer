// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The play queue: what comes, in order, to move, take out or jump to; and the queues this profile has elsewhere.
import { useState } from 'react'
import { t } from '../../i18n'
import { IconClose, IconDown, IconGrip, IconUp } from '../../icons'
import { IconButton } from '../../ui/Button'
import { toast } from '../../ui/Toast'
import {
  getPicturePath, listQueues, moveInQueue, removeFromQueue, startQueue, type QueueEntry, type QueueSummary,
} from '../api/client.generated'
import { BASE, type Http } from '../api/http'
import { clock } from '../player/media'
import { Spinner } from '../ui/parts'
import { why } from '../words'
import { afterCurrent, movedTo } from './model'
import type { Engine } from './useEngine'

/** "N to come · time", of what is after the one playing. */
function toCome(items: QueueEntry[], current: string | undefined) {
  const rest = items.slice(items.findIndex((x) => x.entryId === current) + 1)
  return t('{n} to come · {time}', { n: rest.length, time: clock(rest.reduce((a, x) => a + x.runtimeMs, 0) / 1000) })
}

export function QueuePanel({ http, engine, close }: { http: Http; engine: Engine; close: () => void }) {
  const { store } = engine
  const q = store.queue
  const [dragged, setDragged] = useState('')
  const [said, setSaid] = useState('')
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
    await store.change(async (version) => store.take(await removeFromQueue(http, e.entryId, { version })))
    setSaid(t('Removed {title}', { title: e.title }))
    engine.settle()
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

  return (
    <section className="mu-panel" aria-label={t('Queue')}>
      <header className="mu-panel-head">
        <h2>{t('Queue')}</h2>
        {!!q?.items.length && <button type="button" className="btn sm ghost" onClick={() => void clear()}>{t('Clear')}</button>}
        <IconButton label={t('Hide the queue')} hideTip onClick={close}><IconClose /></IconButton>
      </header>
      <p className="sr-only" role="status">{said}</p>
      {q && q.items.length > 1 && <p className="mu-none">{toCome(q.items, q.current)}</p>}
      {!q ? (store.failed ? <p role="alert">{why(store.failed)}</p> : <Spinner />) : !q.items.length ? <p className="mu-none">{t('Nothing is queued.')}</p> : (
        <ol className="mu-queue">
          {q.items.map((e, i) => (
            <li key={e.entryId} aria-current={e.entryId === q.current ? 'true' : undefined} draggable
              data-dragged={dragged === e.entryId ? '' : undefined}
              onDragStart={(ev) => { setDragged(e.entryId); ev.dataTransfer.effectAllowed = 'move'; ev.dataTransfer.setData('text/plain', e.title) }}
              onDragEnd={() => setDragged('')}
              onDragOver={(ev) => { if (dragged) ev.preventDefault() }}
              onDrop={(ev) => { ev.preventDefault(); const one = q.items.find((x) => x.entryId === dragged); setDragged(''); if (one) void move(one, () => i) }}>
              <span className="mu-grip" aria-hidden="true"><IconGrip /></span>
              <button type="button" className="mu-entry" onClick={() => void engine.jump(e)} aria-label={t('Play {title}', { title: e.title })}>
                {e.picture ? <img src={BASE + getPicturePath(e.picture, { w: 96 })} alt="" loading="lazy" /> : <span className="mu-noart" aria-hidden="true">♪</span>}
                <span className="mu-words"><bdi className="mu-title">{e.title}</bdi>{e.subtitle && <bdi className="mu-sub">{e.subtitle}</bdi>}</span>
                <span className="mu-len">{e.runtimeMs ? clock(e.runtimeMs / 1000) : ''}</span>
              </button>
              <span className="mu-acts">
                {e.entryId !== q.current && !!q.current && <button type="button" className="btn sm ghost" aria-label={t('Play {title} next', { title: e.title })} onClick={() => void move(e, () => afterCurrent(q, e.entryId))}>{t('Play next')}</button>}
                <IconButton label={t('Move {title} up', { title: e.title })} hideTip size="sm" disabled={i === 0} onClick={() => void move(e, (at) => at - 1)}><IconUp /></IconButton>
                <IconButton label={t('Move {title} down', { title: e.title })} hideTip size="sm" disabled={i === q.items.length - 1} onClick={() => void move(e, (at) => at + 1)}><IconDown /></IconButton>
                <IconButton label={t('Remove {title} from the queue', { title: e.title })} hideTip size="sm" onClick={() => void remove(e)}><IconClose /></IconButton>
              </span>
            </li>
          ))}
        </ol>
      )}
      <div className="mu-elsewhere">
        <button type="button" className="btn sm" aria-expanded={!!elsewhere} onClick={() => (elsewhere ? setElsewhere(null) : void others())}>{t('Carry on from another device')}</button>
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
