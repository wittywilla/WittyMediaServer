// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Shown in place of a page when this app and the server have different versions of SDUI (version.ts): an app draws
// one version only, so it says which side is older and what to do about it.

import { EmptyState } from '../../components/common'
import { IconRefresh } from '../../icons'
import { t } from '../../i18n'
import { LinkButton } from '../../ui/Button'
import type { Older } from '../version'

export function UpdateScreen({ older, admin }: { older: Older; admin: boolean }) {
  const app = older === 'app'
  const title = app ? t('Update the app') : t('Update the server')
  return (
    <div role="alert" data-sdui-update={older}>
      <h1 className="sr-only">{title}</h1>
      <EmptyState icon={<IconRefresh />} title={title}
        text={app ? t('This app is older than your server, so it can’t draw its pages. Reload to get the one that goes with it.')
          : admin ? t('This server is older than the app, so the app can’t draw its pages. Update WittyMediaServer, then try again.')
            : t('This server is older than the app, so the app can’t draw its pages. Ask whoever runs this server to update it.')}
        action={app || !admin ? <button type="button" className="btn primary" data-tv-first onClick={() => window.location.reload()}>{app ? t('Reload') : t('Try again')}</button>
          : <LinkButton variant="primary" to="/settings/about">{t('Open Updates')}</LinkButton>} />
    </div>
  )
}
