// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import type { ReactNode } from 'react'
import { ICON_BOX, ICON_PATHS, type IconName } from '../iconPaths'

// The catalogue's built-in icons, drawn from the shapes every app draws (iconPaths.ts, copied from WittyModule).
// A name the catalogue doesn't have is drawn as nothing rather than as a guess.
const isIcon = (name: unknown): name is IconName => typeof name === 'string' && Object.hasOwn(ICON_PATHS, name)

export const sduiIcon = (name: unknown): ReactNode => isIcon(name)
  ? <svg viewBox={`0 0 ${ICON_BOX} ${ICON_BOX}`} width="1.25rem" height="1.25rem" fill="currentColor" aria-hidden="true"><path d={ICON_PATHS[name]} /></svg>
  : null

// The icon for a kind of item, where a card has no picture.
const KIND_ICON: Record<string, IconName> = {
  movie: 'movie', show: 'show', episode: 'show', video: 'video', disc: 'disc', album: 'album', artist: 'artist', track: 'music', book: 'book', audiobook: 'audiobook',
  podcast: 'podcast', game: 'game', photo: 'photo', channel: 'live', recording: 'record', collection: 'collection', library: 'library', genre: 'list',
}
export const kindIcon = (kind: unknown): ReactNode => sduiIcon(typeof kind === 'string' ? KIND_ICON[kind] || 'movie' : 'movie')
