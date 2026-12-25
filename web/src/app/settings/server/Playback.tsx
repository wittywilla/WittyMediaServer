// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { Link } from 'react-router-dom'
import { t } from '../../../i18n'
import { SettingsForm } from '../form'
import { playbackSections } from './playback.fields'
import { SkipAndContent } from './SkipAndContent'
import { WhatsNew } from './WhatsNew'

/** How things play for everyone, and what this profile skips. */
export function Playback() {
  return (
    <SettingsForm title={t('Playback')} sections={playbackSections}
      desc={<>{t('How videos play for everyone on this server. Quality and hardware are under')} <Link to="/settings/transcoding">{t('Converting while you watch')}</Link>.</>}>
      <SkipAndContent />
      <WhatsNew />
    </SettingsForm>
  )
}
