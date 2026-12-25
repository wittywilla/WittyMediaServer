// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { t, tk } from '../../../i18n'
import { SettingsForm } from '../form'
import { transcodingSections } from './transcoding.fields'
import { sentenceLink } from '../../../ui/sentenceLink'

/** What happens while someone watches a video their device can't play as it is. */
export function Transcoding() {
  return (
    <SettingsForm title={t('Converting while you watch')} sections={transcodingSections}
      desc={<>{sentenceLink(tk('What happens while someone watches a video their device can’t play as it is. Your files aren’t changed. To convert files ahead of time, see {link}.'), "/settings/library-transcoding", tk('Converting your library'))}</>} />
  )
}
