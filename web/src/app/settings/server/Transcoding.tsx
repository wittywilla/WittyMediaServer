// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { Link } from 'react-router-dom'
import { t } from '../../../i18n'
import { SettingsForm } from '../form'
import { transcodingSections } from './transcoding.fields'

/** What happens while someone watches a video their device can't play as it is. */
export function Transcoding() {
  return (
    <SettingsForm title={t('Converting while you watch')} sections={transcodingSections}
      desc={<>{t('What happens while someone watches a video their device can’t play as it is. Your files aren’t changed. To convert files ahead of time, see')} <Link to="/settings/library-transcoding">{t('Converting your library')}</Link>.</>} />
  )
}
