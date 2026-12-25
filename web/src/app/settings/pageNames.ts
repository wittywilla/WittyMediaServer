// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the stored pages are called here. A built-in page that one layout serves many of has a title the server fills in
// ({library}, {title}), so it is named for what it is a page of.

import { t, tk, tx } from '../../i18n'
import { filled, idWords } from './pageDoc'

const NAMES: Record<string, string> = {
  library: tk('Library page'), 'library-movies': tk('Library page: movies'), 'library-shows': tk('Library page: shows'), 'library-anime': tk('Library page: anime'),
  'library-music': tk('Library page: music'), 'library-audiobooks': tk('Library page: audiobooks'), 'library-podcasts': tk('Library page: podcasts'),
  'library-photos': tk('Library page: photos'), 'library-books': tk('Library page: books'), 'library-games': tk('Library page: games'),
  detail: tk('Title page: movie, book or game'), 'detail-show': tk('Title page: show'), 'detail-episode': tk('Title page: episode'), 'detail-album': tk('Title page: album'),
  'detail-artist': tk('Title page: artist'), 'detail-collection': tk('Title page: collection'), 'detail-person': tk('Title page: person'),
  creator: tk('Creator page'), markers: tk('Intro and credits markers'), canvas: tk('Looping video behind a title'), studio: tk('Studio page'), network: tk('Network page'),
  category: tk('Category page'), versions: tk('Versions of a title'),
  // Its own title is the same as the page everyone browses.
  'manage-libraries': tk('Manage libraries'), 'manage-category': tk('Manage a category'),
}

export function pageName(page: string, title?: string): string {
  if (page === 'menu') return t('Menu')
  return NAMES[page] ? tx(NAMES[page]) : filled(title ?? '') || idWords(page)
}
