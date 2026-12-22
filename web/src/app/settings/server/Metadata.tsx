// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { t } from '../../../i18n'
import { LinkButton } from '../../../ui/Button'
import type { Settings } from '../../api/client.generated'
import { SettingsForm } from '../form'
import { ConvertLibrary } from './ConvertLibrary'
import { metadataSections } from './metadata.fields'
import { MetadataAgents } from './MetadataAgents'
import { MetadataFolderSection } from './MetadataFolder'

/** Where titles, posters, plots and ratings come from, and what is written back beside the media. */
export function Metadata() {
  const [settings, setSettings] = useState<Settings | null>(null)
  return (
    <SettingsForm title={t('Metadata and artwork')} sections={metadataSections} onSettings={setSettings}
      desc={t('Where titles, posters, plots and ratings come from, and what is saved.')}
      actions={<LinkButton to="/settings/matches">{t('Fix matches')}</LinkButton>}>
      <MetadataAgents />
      <MetadataFolderSection />
      <ConvertLibrary saveMetadata={!!settings?.saveMetadata} />
    </SettingsForm>
  )
}
