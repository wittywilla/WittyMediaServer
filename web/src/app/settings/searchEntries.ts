// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The single settings a search can find and go to, not only the pages. It comes when something is typed.

import { t } from '../../i18n'
import type { Settings } from '../api/client.generated'
import { fieldsOf, present, type SectionSpec } from './form/model'
import type { SearchEntry } from './form/search'
import { healthEntries } from './server/health.fields'
import { metadataSections } from './server/metadata.fields'
import { playbackSections } from './server/playback.fields'
import { CATEGORIES, SKIPS } from './server/skip.fields'
import { transcodingSections } from './server/transcoding.fields'

// A setting the server doesn't list isn't on the page, so it isn't found either.
const of = (page: string, sections: SectionSpec[], saved: Settings | undefined): SearchEntry[] =>
  fieldsOf(sections).filter((f) => !saved || present(f, saved)).map((f) => ({ page, id: f.id, title: f.title, desc: f.desc }))

/** `saved` is only an administrator's to read, and only their pages need it. */
export const searchEntries = (saved: Settings | undefined): SearchEntry[] => [
  ...of('metadata', metadataSections, saved),
  ...of('playback', playbackSections, saved),
  ...of('transcoding', transcodingSections, saved),
  ...SKIPS.map((s) => ({ page: 'autoskip', id: s.id, title: s.title, desc: s.desc })),
  ...CATEGORIES.map((c) => ({ page: 'autoskip', id: c.id, title: c.title })),
  { page: 'lyrics', id: 'lyrics', title: () => t('Find lyrics online') },
  { page: 'lyrics', id: 'music-info', title: () => t('Music information online') },
  { page: 'libraries', id: 'library-grouping', title: () => t('Folders of the same kind') },
  ...healthEntries,
  // The parts of Appearance, each under its own words. The name and logo are an administrator's.
  { page: 'appearance', id: 'theme', title: () => t('Theme'), desc: () => t('colours dark light contrast scheme') },
  { page: 'appearance', id: 'look', title: () => t('Look'), desc: () => t('layout menu style corners type focus') },
  { page: 'appearance', id: 'player', title: () => t('Playing on this device'), desc: () => t('motion television big screen tv mode player spacing moving backgrounds legal notices') },
  ...(saved ? [{ page: 'appearance', id: 'name', title: () => t('Name and logo'), desc: () => t('server name badge picture brand') }] : []),
]
