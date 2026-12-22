// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { t } from '../../../i18n'
import { PageHead } from '../../ui/parts'
import { SkipAndContent } from './SkipAndContent'

/** The same choices as on Playback, for those who aren't administrators: each profile has its own. */
export function AutoSkip() {
  return (
    <>
      <PageHead title={t('Auto skip and content filters')} desc={t('What the player skips by itself and warns about, for the profile signed in here.')} />
      <SkipAndContent />
    </>
  )
}
