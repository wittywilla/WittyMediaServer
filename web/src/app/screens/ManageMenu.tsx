// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The Manage menu of a title's or a library's page, beside the page and not part of what the server drew. Who gets which
// entry is manage.ts's (edit/rules.ts); with none there is no button.

import { useEffect } from 'react'
import { num, t } from '../../i18n'
import { setOver, useOver } from '../../sdui/overHead'
import { IconMore } from '../../icons'
import { Button, IconButton } from '../../ui/Button'
import { Menu, type MenuEntry } from '../../ui/Menu'
import { getAppChoices, getMatchQueue, getMyLimits } from '../api/client.generated'
import { mayMakeCollection } from '../edit/rules.ts'
import { useReload } from '../forms'
import { useMe, useSession } from '../session'
import { manageEntries, type About, type ManageKey, type Sharing } from './manage'
import './screens.css'

const label = (key: ManageKey, kind: string): string => {
  switch (key) {
    case 'edit': return t('Edit details')
    case 'match': return t('Choose the match')
    case 'refresh': return t('Check for new details')
    case 'artwork': return t('Artwork')
    case 'canvas': return t('Canvas')
    case 'markers': return kind === 'show' ? t('Skip times') : kind === 'video' ? t('Chapters') : t('Edit scenes and skips')
    case 'titlefile': return t('Scenes, subtitles and languages')
    case 'intros': return t('Find intros and credits')
    case 'save': return t('Save to collection or playlist')
    case 'share': return t('Share')
    case 'extras': return t('Extras and versions')
    case 'libraryRefresh': return t('Refresh')
    case 'scan': return t('Scan')
    case 'bulk': return t('Edit many titles')
    case 'categories': return t('Categories')
    case 'matches': return t('Fix matches')
  }
}

/** small: only the "…", where a title row has no room for the word. */
export function Manage({ about, open, small }: { about: About; open: (what: ManageKey) => void; small?: boolean }) {
  const { http } = useSession()
  const me = useMe()
  // Only an adult or administrator may make a link, so nobody else is asked about it. Not known is may not.
  const { value } = useReload(async (): Promise<Sharing> => {
    if (about.page !== 'title' || !mayMakeCollection(me)) return {}
    const [choices, limits] = await Promise.all([getAppChoices(http), getMyLimits(http)])
    return { linksOn: choices.shareLinks, limits }
  })
  // How many titles of the library wait for someone to choose their match.
  const library = about.page === 'library' && me?.role === 'admin' ? about.id : ''
  const queue = useReload(async () => (library ? (await getMatchQueue(http, { library, limit: 1 })).counts.find((c) => c.state === 'review')?.count ?? 0 : 0))
  const waiting = queue.value ?? 0
  const groups = manageEntries(about, me, value ?? {})
  // On a phone over a view's own heading, Customize is in this menu: one button.
  const { more, ways } = useOver()
  const lists = about.page === 'library' && !!groups.length
  useEffect(() => {
    if (!lists) return
    setOver({ menu: true })
    return () => setOver({ menu: false })
  }, [lists])
  const there = !!small && !!groups.length
  useEffect(() => {
    if (!there) return
    setOver({ manage: true })
    return () => setOver({ manage: false })
  }, [there])
  if (!groups.length) return null
  const items = groups.flatMap((keys, n): MenuEntry[] => [
    ...(n ? [{ kind: 'separator' as const, key: 'sep' + n }] : []),
    ...keys.map((key) => (key === 'matches'
      ? { key, label: label(key, about.kind), hint: waiting ? t('{count} waiting', { count: num(waiting) }) : undefined, to: '/settings/matches?library=' + encodeURIComponent(about.id) }
      : { key, label: label(key, about.kind), onSelect: () => open(key) })),
  ])
  if (about.page === 'library' && ways.length) items.push({ kind: 'separator', key: 'sepWays' }, ...ways.map((w) => ({ key: w.id, label: w.label, onSelect: w.open })))
  if (small && more) items.push({ kind: 'separator', key: 'sepMore' }, { key: 'customise', label: more.label, onSelect: more.open })
  return (
    <div className="screen-manage">
      <Menu label={t('Manage')} items={items} trigger={(p) => (small ? <IconButton {...p} label={t('Manage')} hideTip size="sm"><IconMore size={16} /></IconButton> : <Button {...p} size="sm" icon={<IconMore size={16} />}>{t('Manage')}</Button>)} />
    </div>
  )
}
