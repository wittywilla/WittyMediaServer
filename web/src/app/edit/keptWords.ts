// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Why the server kept a .wittyinfo or .wittyaudio itself instead of writing it beside the media (keptBecause in the
// answer to a change), in plain words, the same in every editor.

import { t } from '../../i18n'

/** null when the server says no reason. */
export function keptWords(because: string | undefined, beside: 'video' | 'song'): string | null {
  switch (because) {
    case 'readOnlyLibrary': return t('This library is read-only, so the server keeps this itself. It still shows in the player.')
    case 'off': return t('Writing beside media is turned off in Settings, so the server keeps this itself. It still shows in the player.')
    case 'folder': return beside === 'song'
      ? t('The song’s folder can’t be written to, so the server keeps this itself. It still shows in the player.')
      : t('The video’s folder can’t be written to, so the server keeps this itself. It still shows in the player.')
    default: return null
  }
}
