// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { t } from '../../../i18n'
import { LinkButton } from '../../../ui/Button'
import { Notice } from '../../../ui/Notice'
import { listModules } from '../../api/client.generated'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { PROTECTION } from './waived'

/** The banner on a page that doesn't read the list of modules itself. */
export function WaivedNow() {
  const { http } = useSession()
  const { value, reload } = useReload(() => listModules(http))
  useChanges(['module', 'server'], reload)
  return <WaivedBanner waived={value?.waived ?? []} />
}

/** Stays wherever modules are managed for as long as they run without a part of the box. `waived` is the server's words. */
export function WaivedBanner({ waived }: { waived: string[] }) {
  if (!waived.length) return null
  return (
    <div className="mod-box-state">
      <Notice tone="warn" title={t('Modules run without some of their protection')} action={<LinkButton size="sm" to={PROTECTION}>{t('Module protection')}</LinkButton>}>
        {t('A module on this server could:')}
        <ul className="mod-box-list">{waived.map((w) => <li key={w}><bdi>{w}</bdi></li>)}</ul>
      </Notice>
    </div>
  )
}
