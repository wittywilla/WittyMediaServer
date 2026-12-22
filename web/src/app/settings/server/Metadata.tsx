// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { t } from '../../../i18n'
import { LinkButton } from '../../../ui/Button'
import { ListingsStep } from '../../setup/Listings'
import '../../setup/setup.css'
import type { Settings } from '../../api/client.generated'
import { SettingsForm } from '../form'
import { Row, Section } from '../../ui/parts'
import { ConvertLibrary } from './ConvertLibrary'
import { LogoSection } from './LogoSection'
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
      <Section title={t('Music')}>
        <Row label={t('Lyrics and music information')} desc={t('What is looked up online for songs and artists.')}>
          <LinkButton to="/settings/lyrics">{t('Open')}</LinkButton>
        </Row>
      </Section>
      <MetadataAgents />
      <LogoSection />
      <Section id="streaming-listings" title={t('Streaming listings')}><div className="app-pad"><ListingsStep head={null} actions={null} /></div></Section>
      <MetadataFolderSection />
      <ConvertLibrary saveMetadata={!!settings?.saveMetadata} />
    </SettingsForm>
  )
}
