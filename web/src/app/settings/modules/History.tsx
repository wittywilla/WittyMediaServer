// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { useSearchParams } from 'react-router-dom'
import { date, t } from '../../../i18n'
import { IconRefresh } from '../../../icons'
import { Button } from '../../../ui/Button'
import { EmptyState } from '../../../ui/EmptyState'
import { listModuleEvents, type ModuleEvent } from '../../api/client.generated'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, PageHead, Row, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { attempt } from './data'
import { Back } from './ModulePage'

const PAGE = 50

const happened = (e: ModuleEvent): string => {
  switch (e.what) {
    case 'installed': return t('Installed')
    case 'reinstalled': return t('Installed again')
    case 'updated': return t('Updated')
    case 'waiting': return t('An update waits')
    case 'agreed': return t('An update was agreed to')
    case 'declined': return t('An update was declined')
    case 'went-back': return t('Went back to an earlier version')
    case 'failed': return t('Kept failing')
    case 'page-failed': return t('A page failed')
    case 'removed': return t('Removed')
    case 'pinned': return t('Kept at its version')
    case 'unpinned': return t('May update again')
    case 'auto-update-on': return t('Updates by itself')
    case 'auto-update-off': return t('No longer updates by itself')
    case 'taken-back': return t('An accepted risk was taken back')
    case 'unsafe': return t('Turned off as unsafe')
    case 'kept-off': return t('Kept off')
    case 'enabled': return t('Turned on')
    case 'disabled': return t('Turned off')
    case 'secret-set': return t('A secret setting was saved')
    case 'secret-removed': return t('A secret setting was removed')
    case 'store-added': return t('A store was added')
    case 'store-removed': return t('A store was removed')
    case 'store-on': return t('A store is used again')
    case 'store-off': return t('A store is no longer used')
    default: return e.what
  }
}

/** Every change to the programs that run on this server as modules, the latest first. */
export function History() {
  const { http } = useSession()
  const module = useSearchParams()[0].get('module') || undefined
  const first = useReload(() => listModuleEvents(http, { module, limit: PAGE }))
  const [older, setOlder] = useState<ModuleEvent[]>([])
  const [end, setEnd] = useState(false)
  const [busy, setBusy] = useState(false)
  useChanges(['module'], first.reload)
  const top = first.value?.events
  // What was read before may be in the newer part by now.
  const events = top && [...top, ...older.filter((o) => !top.length || o.id < top[top.length - 1].id)]
  const more = async () => {
    setBusy(true)
    await attempt(async () => {
      const next = (await listModuleEvents(http, { module, limit: PAGE, before: events![events!.length - 1].id })).events
      setOlder([...events!.slice(top!.length), ...next])
      setEnd(next.length < PAGE)
    })
    setBusy(false)
  }
  return (
    <>
      <Back />
      <PageHead title={t('What happened')} desc={module ? t('Every change to {module}, and who made it.', { module }) : t('Every change to the modules on this server, and who made it.')}
        actions={<Button icon={<IconRefresh />} onClick={first.reload}>{t('Refresh')}</Button>} />
      {!events ? (first.failed ? <LoadFailed what={t('What happened')} why={why(first.failed)} retry={first.reload} /> : <Spinner />)
        : !events.length ? <EmptyState title={t('Nothing has happened yet')} />
        : (
          <Section>
            {events.map((e) => (
              <Row key={e.id} label={<>{happened(e)}{e.module && <> · <bdi>{e.module}</bdi></>}{e.version && <bdi className="muted"> {e.version}</bdi>}</>}
                desc={<>{date(e.at, { dateStyle: 'medium', timeStyle: 'short' })} · <bdi>{e.actor ?? t('The server')}</bdi>{e.detail && <> · {e.detail}</>}</>} />
            ))}
          </Section>
        )}
      {events && !!events.length && !end && events.length >= PAGE && <Button busy={busy} onClick={() => void more()}>{t('Show more')}</Button>}
    </>
  )
}
