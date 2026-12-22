// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The rules of a book's bookmarks, apart from the page. Pure.

/** A reader's place (a page, or "<chapter>.<fraction>") as a bookmark keeps it: in thousandths, as saveProgress does. */
export const markOf = (position: number): number => Math.max(0, Math.round(position * 1000))
export const placeOf = (positionMs: number): number => positionMs / 1000

/** The name a bookmark is kept under: what was typed, else the words for its place. At most 200 characters. */
export const markName = (typed: string, place: string): string => [...(typed.trim() || place)].slice(0, 200).join('')

/** Deletes only after a plain yes: no, a closed question and a question that failed all keep the bookmark. */
export async function deleteIfSure(sure: () => Promise<boolean>, remove: () => Promise<unknown>): Promise<boolean> {
  if (await sure().catch(() => false) !== true) return false
  await remove()
  return true
}
