// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A newer version of the server, said to administrators at the top of Home and Settings, until they choose Remind me later
// for that version. The choice is kept with their profile (preferences: updateLater), so it follows them everywhere.
import { useEffect, useState } from 'react'
import { t, tn } from '../i18n'
import { safeLink } from '../safeLink'
import { useUserPref } from '../ui/userPrefs'
import { Button, LinkButton } from '../ui/Button'
import { Notice } from '../ui/Notice'
import { toast } from '../ui/Toast'
import { getAfterUpdate, getUpdate, type UpdateStatus } from './api/client.generated'
import { useSession } from './session'
import { useChanges } from './events'
import { newer } from './updates'

/** After an update of the server: modules that are on and don't run on this version wait for an administrator. */
export function ModuleChoiceBanner() {
  const { http } = useSession()
  const [left, setLeft] = useState(0)
  const ask = () => { getAfterUpdate(http).then((a) => setLeft(a.left), () => { /* the page itself says why */ }) }
  useEffect(ask, [http]) // eslint-disable-line react-hooks/exhaustive-deps
  useChanges(['server'], ask)
  if (!left) return null
  return (
    <div className="upd-banner">
      <Notice tone="warn" title={tn('{n} module needs your choice', '{n} modules need your choice', left, { n: left })}
        action={<LinkButton variant="primary" size="sm" to="/page/admin%2Fafter-update">{t('Choose')}</LinkButton>}>
        {t('Modules that don’t run on this version of the server stay off until you update or remove them.')}
      </Notice>
    </div>
  )
}

export function UpdateBanner() {
  const { http } = useSession()
  const [status, setStatus] = useState<UpdateStatus | null>(null)
  const [later, setLater] = useUserPref('updateLater', '')
  useEffect(() => { getUpdate(http).then(setStatus, () => { /* the update page says why */ }) }, [http])
  const latest = newer(status)
  if (!status || !latest || later === latest.version) return null
  const notes = safeLink(latest.url)
  return (
    <div className="upd-banner">
      <Notice tone="info" title={t('WittyMediaServer {version} is available', { version: latest.version })} action={
        <div className="upd-banner-actions">
          <LinkButton variant="primary" size="sm" to="/settings/updates">{status.method === 'docker' ? t('How to update') : t('Update')}</LinkButton>
          {notes && <a className="btn sm" href={notes} target="_blank" rel="noopener noreferrer">{t('What’s new')}<span className="sr-only"> {t('(opens in a new tab)')}</span></a>}
          <Button variant="ghost" size="sm" onClick={() => { setLater(latest.version).catch(() => toast(t('Could not save that'), { tone: 'danger' })) }}>{t('Remind me later')}</Button>
        </div>
      }>{latest.title && latest.title !== latest.version ? latest.title : t('A newer version of the server is ready to install.')}</Notice>
    </div>
  )
}
