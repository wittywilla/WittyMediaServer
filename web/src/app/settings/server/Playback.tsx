// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { t, tk } from '../../../i18n'
import { SettingsForm } from '../form'
import { playbackSections } from './playback.fields'
import { SkipAndContent } from './SkipAndContent'
import { WhatsNew } from './WhatsNew'
import { sentenceLink } from '../../../ui/sentenceLink'

/** How things play for everyone, and what this profile skips. */
export function Playback() {
  return (
    <SettingsForm title={t('Playback')} sections={playbackSections}
      desc={<>{sentenceLink(tk('How videos play for everyone on this server. Quality and hardware are under {link}.'), "/settings/transcoding", tk('Converting while you watch'))}</>}>
      <SkipAndContent />
      <WhatsNew />
    </SettingsForm>
  )
}
