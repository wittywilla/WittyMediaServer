// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { useSearchParams } from 'react-router-dom'
import { date, list, t, tx } from '../../../i18n'
import { IconRefresh } from '../../../icons'
import { Button } from '../../../ui/Button'
import { EmptyState } from '../../../ui/EmptyState'
import { listModuleEvents, type ModuleEvent } from '../../api/client.generated'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, PageHead, Row, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { channelName } from './Channels'
import { attempt } from './data'
import { Back } from './ModulePage'
import { WaivedNow } from './WaivedBanner'
import { partName } from './waived'
import type { Channel } from './channelModel'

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
    case 'turned-on': return t('Turned on')
    case 'turned-off': return t('Turned off')
    case 'damaged': return t('Its files were damaged, so it was stopped')
    case 'box-waived': return e.detail === 'nothing' ? t('Modules need all of their protection again') : t('Modules may run with less protection')
    case 'channel': return t('Release channel changed')
    case 'default-channel': return t('The server’s release channel changed')
    case 'ready': return t('Made ready for the new server version')
    case 'secret-set': return t('A secret setting was saved')
    case 'secret-removed': return t('A secret setting was removed')
    case 'store-added': return t('A store was added')
    case 'store-removed': return t('A store was removed')
    case 'store-on': return t('A store is used again')
    case 'store-off': return t('A store is no longer used')
    default: return e.what
  }
}

const RISKS: Record<string, () => string> = {
  unfinished: () => t('not finished'), broken: () => t('taken back by its makers'), failed: () => t('kept failing here'), older: () => t('an older version'),
  server: () => t('made for another server version'), key: () => t('signed with another key'), publisher: () => t('a publisher not known here'),
}

// What the server wrote beside the event: a sentence of its own, or a word or two that are made into one here.
const beside = (e: ModuleEvent): string => {
  const d = e.detail
  if (!d) return ''
  switch (e.what) {
    case 'box-waived': return d === 'nothing' ? '' : t('Without: {parts}', { parts: list(d.split(' ').map(partName)) })
    case 'channel': case 'default-channel': return d === 'default' ? t('Follows the server’s channel') : t('Now {channel}', { channel: channelName(d as Channel) })
    case 'installed': case 'reinstalled': case 'updated': case 'went-back': {
      const words = d.split(', ')
      if (words.every((w) => Object.hasOwn(RISKS, w))) return t('Accepted: {risks}', { risks: list(words.map((w) => RISKS[w]())) })
      return t('Before: {version}', { version: d })
    }
    case 'agreed': case 'turned-on': return t('Allowed: {what}', { what: d })
    case 'secret-set': case 'secret-removed': return t('Setting: {name}', { name: d })
    default: return tx(d)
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
      <WaivedNow />
      <PageHead title={t('What happened')} desc={module ? t('Every change to {module}, and who made it.', { module }) : t('Every change to the modules on this server, and who made it.')}
        actions={<Button icon={<IconRefresh />} onClick={first.reload}>{t('Refresh')}</Button>} />
      {!events ? (first.failed ? <LoadFailed what={t('What happened')} why={why(first.failed)} retry={first.reload} /> : <Spinner />)
        : !events.length ? <EmptyState title={t('Nothing has happened yet')} />
        : (
          <Section>
            {events.map((e) => (
              <Row key={e.id} label={<span>{happened(e)}{e.module && <> · <bdi>{e.module}</bdi></>}{e.version && <> <bdi className="muted">{e.version}</bdi></>}</span>}
                desc={<>{date(e.at, { dateStyle: 'medium', timeStyle: 'short' })} · <bdi>{e.actor ?? t('The server')}</bdi>{beside(e) && <> · <bdi>{beside(e)}</bdi></>}</>} />
            ))}
          </Section>
        )}
      {events && !!events.length && !end && events.length >= PAGE && <Button busy={busy} onClick={() => void more()}>{t('Show more')}</Button>}
    </>
  )
}
