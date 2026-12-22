// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A newer version of the server, said to administrators at the top of Home and Settings, until they choose Remind me later
// for that version on this device.
import { useEffect, useState } from 'react'
import { t } from '../i18n'
import { safeLink } from '../safeLink'
import { Button, LinkButton } from '../ui/Button'
import { Notice } from '../ui/Notice'
import { getUpdate, type UpdateStatus } from './api/client.generated'
import { useSession } from './session'

const KEY = 'witty.updateLater'
const kept = () => { try { return localStorage.getItem(KEY) } catch { return null } }

export function UpdateBanner() {
  const { http } = useSession()
  const [status, setStatus] = useState<UpdateStatus | null>(null)
  const [later, setLater] = useState(kept)
  useEffect(() => { getUpdate(http).then(setStatus, () => { /* the update page says why */ }) }, [http])
  const latest = status?.latest
  if (!status || !latest || latest.version === status.current || later === latest.version) return null
  const notes = safeLink(latest.url)
  return (
    <div className="upd-banner">
      <Notice tone="info" title={t('WittyMediaServer {version} is available', { version: latest.version })} action={
        <div className="upd-banner-actions">
          <LinkButton variant="primary" size="sm" to="/page/admin%2Fupdate">{status.method === 'docker' ? t('How to update') : t('Update')}</LinkButton>
          {notes && <a className="btn sm" href={notes} target="_blank" rel="noopener noreferrer">{t('What’s new')}<span className="sr-only"> {t('(opens in a new tab)')}</span></a>}
          <Button variant="ghost" size="sm" onClick={() => { try { localStorage.setItem(KEY, latest.version) } catch { /* only until the page is loaded again */ } setLater(latest.version) }}>{t('Remind me later')}</Button>
        </div>
      }>{latest.title && latest.title !== latest.version ? latest.title : t('A newer version of the server is ready to install.')}</Notice>
    </div>
  )
}
