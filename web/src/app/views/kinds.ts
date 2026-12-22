// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Which titles have a page of the app's own to open in: an audiobook's chapters, a photo. Pure.

/** Holds other titles, so it is never a picture itself. */
const CONTAINERS = ['artist', 'album', 'show', 'season']

/**
 * The app's page for this title by its kind and its library's kind, or null where the player or the server's page is it.
 * The contract has no kind of its own for a photo: in a library of photos, what holds nothing and runs for no time is one.
 */
export function ownPage(item: string, kind: string | undefined, libraryKind?: string, runtimeMs?: number): string | null {
  if (!kind) return null
  if (kind === 'audiobook' || (libraryKind === 'audiobooks' && (kind === 'album' || kind === 'track'))) return '/listen/' + encodeURIComponent(item)
  if (kind === 'photo' || (libraryKind === 'photos' && !CONTAINERS.includes(kind) && !runtimeMs)) return '/photo/' + encodeURIComponent(item)
  return null
}
