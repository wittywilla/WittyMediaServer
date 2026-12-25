// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What was taken out of libraries, and what was changed lately; each can be put back.

import { useState } from 'react'
import { date, t, tn } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { EmptyState } from '../../../ui/EmptyState'
import { toast } from '../../../ui/Toast'
import { listMetaHistory, listRemovedTitles, restoreRemovedTitle, undoMetaBatch, type Library } from '../../api/client.generated'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, Row, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'

const when = (at: string) => date(at, { dateStyle: 'medium', timeStyle: 'short' })

/** The server names a kind of change by a short code; these are the words for each. One it adds later shows as it is. */
function changeName(action: string): string {
  switch (action) {
    case 'match': return t('Matched')
    case 'remove-match': return t('Match removed')
    case 'leave': return t('Left as it is')
    case 'edit': return t('Details edited')
    case 'bulk': return t('Edited together')
    case 'revert': return t('Changes reverted')
    case 'refresh': return t('Details fetched again')
    case 'tidy': return t('Music tidied')
    case 'renumber': return t('Episodes renumbered')
    case 'metadata folder': return t('Read from the metadata folder')
    default: return action
  }
}

export function Removed({ library, libraries }: { library: string; libraries: Library[] }) {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => listRemovedTitles(http, library ? { library } : undefined))
  const [was, setWas] = useState(library)
  if (was !== library) { setWas(library); reload() }
  const [busy, setBusy] = useState('')
  const back = async (path: string, title: string) => {
    setBusy(path)
    try { await restoreRemovedTitle(http, { path }); toast(t('{title} is back in its library', { title })); reload() } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy('') }
  }
  const removed = value?.removed
  if (failed && !removed) return <LoadFailed what={t('The removed titles')} why={why(failed)} retry={reload} />
  if (!removed) return <Spinner />
  if (!removed.length) return <EmptyState title={t('Nothing has been taken out')} text={t('A title you remove from a library is listed here, and can be put back.')} />
  return (
    <Section>
      {removed.map((r) => (
        <Row key={r.path} label={<bdi>{r.title}</bdi>}
          desc={<><span className="mx-file" dir="ltr">{r.path}</span><br /><span>{libraries.find((l) => l.id === r.libraryId)?.name} · {t('Removed {time}', { time: when(r.at) })}</span></>}>
          <Button size="sm" busy={busy === r.path} onClick={() => void back(r.path, r.title)} aria-label={t('Put {title} back', { title: r.title })}>{t('Put back')}</Button>
        </Row>
      ))}
    </Section>
  )
}

export function History({ changed }: { changed: () => void }) {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => listMetaHistory(http))
  const [busy, setBusy] = useState('')
  const undo = async (batch: string) => {
    setBusy(batch)
    try {
      const { undone } = await undoMetaBatch(http, { batch })
      toast(tn('{count} change put back', '{count} changes put back', undone))
      reload(); changed()
    } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy('') }
  }
  const history = value?.history
  if (failed && !history) return <LoadFailed what={t('The changes')} why={why(failed)} retry={reload} />
  if (!history) return <Spinner />
  if (!history.length) return <EmptyState title={t('No changes yet')} text={t('Every change to a title’s details is listed here, newest first, and can be undone.')} />
  return (
    <Section>
      {history.map((h) => (
        <Row key={h.batch} label={<span>{changeName(h.action)}{h.title && <>: <bdi>{h.title}</bdi></>}</span>}
          desc={<>{h.count > 1 && <span>{tn('{count} title', '{count} titles', h.count)} · </span>}{h.user && <span><bdi>{h.user}</bdi> · </span>}<span>{when(h.at)}</span></>}>
          {h.undone ? <span className="set-pill">{t('Undone')}</span>
            : <Button size="sm" busy={busy === h.batch} onClick={() => void undo(h.batch)} aria-label={t('Undo {action}: {title}', { action: changeName(h.action), title: h.title })}>{t('Undo')}</Button>}
        </Row>
      ))}
    </Section>
  )
}
