// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState } from 'react'
import { t } from '../i18n'
import { Button } from '../ui/Button'
import { toast } from '../ui/Toast'
import { useSession } from './session'
import { useHeadingFocus, useTitle } from './ui/a11y'
import { StandaloneCard } from './ui/parts'
import { why } from './words'

/** How often the page asks by itself whether an administrator is done. */
const AGAIN = 15_000

/** What everyone but administrators sees from an update of the server until an administrator has finished it. */
export default function AfterUpdate() {
  const { server, refresh, signOut } = useSession()
  const [busy, setBusy] = useState(false)
  useTitle(t('Updates'))
  useHeadingFocus('after-update', true)
  useEffect(() => {
    // A page nobody looks at asks nothing; it asks as soon as it's looked at again.
    const ask = () => { if (!document.hidden) refresh().catch(() => {}) }
    const timer = setInterval(ask, AGAIN)
    document.addEventListener('visibilitychange', ask)
    return () => { clearInterval(timer); document.removeEventListener('visibilitychange', ask) }
  }, [refresh])
  const now = (work: () => Promise<void>) => {
    setBusy(true)
    work().catch((e) => toast(why(e), { tone: 'danger' })).finally(() => setBusy(false))
  }
  return (
    <StandaloneCard server={server}>
      <h1>{t('{server} was just updated. An admin needs to finish setting it up before you can use it.', { server: server.name })}</h1>
      <div className="sa-actions">
        <Button variant="primary" size="big" disabled={busy} onClick={() => now(refresh)}>{t('Check again')}</Button>
        <Button size="big" disabled={busy} onClick={() => now(signOut)}>{t('Sign in as someone else')}</Button>
      </div>
    </StandaloneCard>
  )
}
