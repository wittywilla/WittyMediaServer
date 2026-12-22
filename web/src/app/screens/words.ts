// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { t } from '../../i18n'
import type { Missing } from './natives'

/** What a person is told when the browser has nothing for a screen a page asks for. */
export const missingWords = (what: Missing): string => {
  switch (what) {
    case 'download': return t('A title can’t be downloaded in the browser.')
    case 'downloads': return t('The browser keeps no downloads on this device.')
    case 'nowPlaying': return t('What is playing shows in the player in the corner.')
    case 'watchParty': return t('Watch parties can’t be started in the browser.')
    case 'liveTv': return t('Live TV can’t be watched in the browser.')
    default: return t('This isn’t available in the browser.')
  }
}
