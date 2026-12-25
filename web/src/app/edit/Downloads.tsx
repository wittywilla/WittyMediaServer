// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The queue of special features being downloaded: how far each is, and pausing, resuming, retrying and cancelling.

import { useEffect, useRef } from 'react'
import { t } from '../../i18n'
import { fileSizeText } from '../../sizeText'
import { Button } from '../../ui/Button'
import { toast } from '../../ui/Toast'
import { removeSpecialDownload, steerSpecialDownload, type DownloadQueue, type QueuedDownload } from '../api/client.generated'
import { useSession } from '../session'
import { Bar, Section } from '../ui/parts'
import { why } from '../words'

const stateWords = (state: string) => {
  switch (state) {
    case 'waiting': return t('Waiting for its turn')
    case 'running': return t('Downloading')
    case 'paused': return t('Paused')
    case 'failed': return t('Failed')
    default: return t('Downloaded and added')
  }
}

/** Shows the queue, asking again every two seconds while something is on its way. `done` is told when one arrives. */
export function Downloads({ queue, reload, done }: { queue: DownloadQueue | null; reload: () => void; done: () => void }) {
  const list = queue?.downloads ?? []
  const moving = list.some((d) => d.state === 'waiting' || d.state === 'running')
  const arrived = list.filter((d) => d.state === 'done').length
  const before = useRef<number | null>(null)
  useEffect(() => {
    if (!moving) return
    const timer = setInterval(reload, 2000)
    return () => clearInterval(timer)
  }, [moving, reload])
  useEffect(() => {
    if (queue === null) return
    if (before.current !== null && arrived > before.current) done()
    before.current = arrived
  }, [queue, arrived, done])
  if (!list.length) return null
  return (
    <Section id="specials-downloads" title={t('Downloads')}>
      <ul className="sp-rows">{list.map((d) => <Entry key={d.id} entry={d} reload={reload} />)}</ul>
    </Section>
  )
}

function Entry({ entry, reload }: { entry: QueuedDownload; reload: () => void }) {
  const { http } = useSession()
  const run = async (work: () => Promise<unknown>) => {
    try { await work() } catch (e) { toast(why(e), { tone: 'danger' }) } finally { reload() }
  }
  const { state } = entry
  const percent = entry.sizeBytes ? Math.min(100, Math.floor((entry.gotBytes * 100) / entry.sizeBytes)) : undefined
  const button = (label: string, work: () => Promise<unknown>) => (
    <Button size="sm" aria-label={t('{action}: {title}', { action: label, title: entry.title })} onClick={() => void run(work)}>{label}</Button>
  )
  return (
    <li>
      <div className="sp-row">
        <div className="sp-what">
          <b><bdi>{entry.title}</bdi></b>
          <span className="muted"><bdi>{entry.onTitle}</bdi></span>
          <span role="status">{stateWords(state)}</span>
          {entry.sizeBytes && state !== 'done' ? <span className="muted">{t('{done} of {total}', { done: fileSizeText(entry.gotBytes), total: fileSizeText(entry.sizeBytes) })}</span> : null}
          {entry.error && <span>{entry.error}</span>}
        </div>
        <div className="sp-actions">
          {(state === 'waiting' || state === 'running') && button(t('Pause'), () => steerSpecialDownload(http, entry.id, { action: 'pause' }))}
          {state === 'paused' && button(t('Resume'), () => steerSpecialDownload(http, entry.id, { action: 'resume' }))}
          {state === 'failed' && button(t('Retry'), () => steerSpecialDownload(http, entry.id, { action: 'retry' }))}
          {button(state === 'done' || state === 'failed' ? t('Clear') : t('Cancel'), () => removeSpecialDownload(http, entry.id))}
        </div>
      </div>
      {(state === 'running' || state === 'paused') && <Bar value={percent} label={entry.title} />}
    </li>
  )
}
