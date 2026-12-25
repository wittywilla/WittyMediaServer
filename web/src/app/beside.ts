// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { t } from '../i18n'
import { ask } from '../ui/Overlay'
import { changeSettings, checkLibraryFolders, keepOffFolders } from './api/client.generated'
import type { Http } from './api/http'

/**
 * Before folders are added, and so before their first scan: whether the server may write pictures and .nfo files there.
 * Asked once for the server, and again for folders where another program keeps files of its own. No is what closing the
 * question means, and what is offered first where another program's files lie.
 */
export async function askBeside(http: Http, folders: string[]): Promise<void> {
  if (!folders.length) return
  const found = await checkLibraryFolders(http, { folders })
  if (found.decided && (!found.saving || !found.others)) return
  const others = found.others && t('Another program already keeps files like these there, for example {file}. If another media server still uses these folders, don’t write there.', { file: found.example ?? '' })
  const what = t('The server can write pictures and .nfo files into your media folders, so that they stay with your files if you move them. Files already there are kept.')
  const write = await ask({
    title: t('Write into your media folders?'),
    body: [what, others, found.decided && t('If you don’t, the library these folders go into is read-only: nothing is saved in any of its folders, uploads and converted files included.')].filter(Boolean).join(' '),
    confirm: t('Write there'), cancel: t('Don’t write there'), prefer: found.others ? 'cancel' : undefined,
  })
  // The answer is kept before the folders are added: a scan starts as soon as they are.
  if (!found.decided) await changeSettings(http, { saveMetadata: write })
  else if (!write) await keepOffFolders(http, { folders })
}
