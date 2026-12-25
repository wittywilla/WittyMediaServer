// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the Tidy music page works out itself (tidyRules.test.mjs): which libraries it is for, and what its list shows as
// proposals are decided. No drawing here.

import type { Library, TidyProposal } from '../../api/client.generated'

/** What was done with a proposal. batch: the change to undo, for one that was accepted. */
export type Settled = { batch: string } | 'left'

export const musicLibraries = <L extends Pick<Library, 'kind'>>(all: L[]): L[] => all.filter((l) => l.kind === 'music')

/** The library to show: the one asked for when it is music, else the first. */
export const libraryOf = (asked: string | null, music: Pick<Library, 'id'>[]): string => (music.find((l) => l.id === asked) ?? music[0])?.id ?? ''

/**
 * The list after the server was asked again: what is decided stays in its place, so it can be undone there, what is
 * still proposed is as the server has it now, what no longer is goes, and new ones come last.
 */
export function merged(was: TidyProposal[], now: TidyProposal[], settled: ReadonlyMap<string, Settled>): TidyProposal[] {
  const fresh = new Map(now.map((p) => [p.key, p]))
  const kept = was.flatMap((p) => (settled.has(p.key) ? [p] : fresh.has(p.key) ? [fresh.get(p.key)!] : []))
  const have = new Set(kept.map((p) => p.key))
  return [...kept, ...now.filter((p) => !have.has(p.key))]
}

/** What goes under another name when this one is kept: for one of its own names, only the others. */
export const changing = (p: TidyProposal, name: string) =>
  p.kind === 'artist' || p.kind === 'album' ? p.items.filter((i) => i.title.toLowerCase() !== name.toLowerCase()) : p.items

/** Reasons in the order to say them, without those this app has no words for. */
export const REASONS = ['the', 'and', 'accents', 'punctuation', 'spaces', 'capitals', 'discs', 'sameFolder', 'folderName', 'numbersFit', 'sameArtist', 'sharedAlbum', 'guests', 'oneArtist'] as const
export type Reason = typeof REASONS[number]
export const reasonsOf = (p: Pick<TidyProposal, 'reasons'>): Reason[] => REASONS.filter((r) => p.reasons.includes(r))
