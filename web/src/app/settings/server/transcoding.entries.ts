// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { t } from '../../../i18n'
import type { SearchEntry } from '../form'

const at = (id: string, title: () => string, desc?: () => string): SearchEntry => ({ page: 'library-transcoding', id, title, desc })

export const conversionEntries: SearchEntry[] = [
  at('conversion-run', () => t('How it runs on this server'), () => t('Files at once, processor use, hours, free space.')),
  at('conversion-library', () => t('What should the files become?'), () => t('Each library’s recipe: picture, sound and subtitles.')),
  at('conversion-old', () => t('What happens to the old file?')),
  at('conversion-try', () => t('Try it on one file')),
  at('conversion-whole', () => t('This whole library')),
  at('conversion-leftovers', () => t('Originals and copies')),
  at('conversion-manager', () => t('Transcode manager'), () => t('A connection to a separately installed conversion server.')),
]

export const metadataExtraEntries: SearchEntry[] = [
  { page: 'metadata', id: 'metadata-agents', title: () => t('Custom agents') },
  { page: 'metadata', id: 'metadata-folder', title: () => t('Metadata folder') },
  { page: 'metadata', id: 'metadata-convert', title: () => t('Convert a library') },
]
