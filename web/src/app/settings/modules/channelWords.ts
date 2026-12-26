// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The five release channels as people read them, the same sentences the server's own screens and the website use.
import { t } from '../../../i18n'
import type { Channel } from './channelModel.ts'

/** From calm to rough, which is how they are listed. (list.ts keeps its own order for what a channel offers.) */
export const CHANNEL_ORDER: readonly Channel[] = ['stable', 'beta', 'alpha', 'nightly', 'testing']

export const channelWords = (c: Channel): string => {
  switch (c) {
    case 'stable': return t('Rock solid. Not open yet.')
    case 'beta': return t('Big, solid milestones with few surprises. Not open yet.')
    case 'alpha': return t('A steadier nightly, released at set milestones. Keep backups.')
    case 'nightly': return t('The newest work that has been tested not to break the server. Expect rough edges.')
    default: return t('Major work still in progress. The newest and roughest; things will break.')
  }
}
