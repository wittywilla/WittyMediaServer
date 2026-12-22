// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The You tab: who is watching on the left, and everything that can be set on the right, in its groups.

import { useNavigate } from 'react-router-dom'
import { t } from '../../i18n'
import { leaveTvMode, useTvMode } from '../../tvmode/mode'
import { Button } from '../../ui/Button'
import { ProfilePicture, shownName } from '../profiles'
import { roleName } from '../roles'
import { useMe } from '../session'
import { SettingsRows } from '../settings/Settings'
import { useTitle } from '../ui/a11y'

export default function You() {
  const me = useMe()
  const go = useNavigate()
  const tv = useTvMode()
  useTitle(t('You'))
  return (
    <div className="tv-you">
      <section className="tv-you-who" aria-labelledby="tv-you-name">
        <ProfilePicture who={me} big />
        <h1 id="tv-you-name">{shownName(me)}</h1>
        <p>{roleName(me.role)}</p>
        <div data-nav-group>
          <Button data-tv-first onClick={() => { void go('/switch') }}>{t('Switch account')}</Button>
          {tv && <Button onClick={() => { leaveTvMode(); void go('/', { replace: true }) }}>{t('Leave TV mode')}</Button>}
        </div>
      </section>
      <nav className="tv-you-rows" aria-label={t('Settings')}><SettingsRows /></nav>
    </div>
  )
}
