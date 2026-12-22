// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The Manage menu of a title's or a library's page, beside the page and not part of what the server drew. Who gets which
// entry is manage.ts's (edit/rules.ts); with none there is no button.

import { t } from '../../i18n'
import { IconMore } from '../../icons'
import { Button } from '../../ui/Button'
import { Menu, type MenuEntry } from '../../ui/Menu'
import { getAppChoices, getMyLimits } from '../api/client.generated'
import { mayMakeCollection } from '../edit/rules.ts'
import { useReload } from '../forms'
import { useMe, useSession } from '../session'
import { manageEntries, type About, type ManageKey, type Sharing } from './manage'
import './screens.css'

const label = (key: ManageKey): string => {
  switch (key) {
    case 'edit': return t('Edit details')
    case 'match': return t('Choose the match')
    case 'refresh': return t('Check for new details')
    case 'artwork': return t('Artwork')
    case 'canvas': return t('Canvas')
    case 'markers': return t('Skip times')
    case 'intros': return t('Find intros and credits')
    case 'save': return t('Save to collection or playlist')
    case 'share': return t('Share')
    case 'extras': return t('Extras and versions')
    case 'libraryRefresh': return t('Refresh')
    case 'scan': return t('Scan')
    case 'bulk': return t('Edit many titles')
    case 'categories': return t('Categories')
  }
}

export function Manage({ about, open }: { about: About; open: (what: ManageKey) => void }) {
  const { http } = useSession()
  const me = useMe()
  // Only an adult or administrator may make a link, so nobody else is asked about it. Not known is may not.
  const { value } = useReload(async (): Promise<Sharing> => {
    if (about.page !== 'title' || !mayMakeCollection(me)) return {}
    const [choices, limits] = await Promise.all([getAppChoices(http), getMyLimits(http)])
    return { linksOn: choices.shareLinks, limits }
  })
  const groups = manageEntries(about, me, value ?? {})
  if (!groups.length) return null
  const items = groups.flatMap((keys, n): MenuEntry[] => [
    ...(n ? [{ kind: 'separator' as const, key: 'sep' + n }] : []),
    ...keys.map((key) => ({ key, label: label(key), onSelect: () => open(key) })),
  ])
  return (
    <div className="screen-manage">
      <Menu label={t('Manage')} items={items} trigger={(p) => <Button {...p} size="sm" icon={<IconMore size={16} />}>{t('Manage')}</Button>} />
    </div>
  )
}
