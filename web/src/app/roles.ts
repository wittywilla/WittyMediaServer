// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { t } from '../i18n'
import type { LibraryKind, Role } from './api/client.generated'

export const roleName = (role: Role): string => {
  switch (role) {
    case 'admin': return t('Administrator')
    case 'adult': return t('Adult')
    case 'kids': return t('Kids')
    case 'guest': return t('Guest')
    // A kind of account a later server adds: its own word is all there is.
    default: return role
  }
}

export const LIBRARY_KINDS: LibraryKind[] = ['movies', 'shows', 'anime', 'discs', 'videos', 'commercials', 'music', 'musicvideos', 'audiobooks', 'podcasts', 'books', 'photos', 'shorts', 'channels', 'radio', 'games']

export const kindName = (kind: LibraryKind): string => {
  switch (kind) {
    case 'movies': return t('Movies')
    case 'shows': return t('TV shows')
    case 'music': return t('Music')
    case 'videos': return t('Home videos')
    case 'anime': return t('Anime')
    case 'discs': return t('Discs')
    case 'commercials': return t('Commercials')
    case 'musicvideos': return t('Music videos')
    case 'audiobooks': return t('Audiobooks')
    case 'podcasts': return t('Podcasts')
    case 'books': return t('Books')
    case 'photos': return t('Photos')
    case 'shorts': return t('Vertical videos')
    case 'channels': return t('Creator videos')
    case 'radio': return t('Radio')
    case 'games': return t('Games')
    // A kind a module adds, named by the server.
    default: return kind
  }
}
