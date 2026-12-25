// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Where the open book is, said by whichever reader shows it (the app's own or a module's view), for a reading aloud
// being recorded: in thousandths of a chapter or page, the number saveProgress takes.

const at = new Map<string, number>()
const heard = new Set<(item: string, positionMs: number) => void>()

export function readerAt(item: string, positionMs: number): void {
  if (at.get(item) === positionMs) return
  at.set(item, positionMs)
  heard.forEach((f) => f(item, positionMs))
}

export const placeOfBook = (item: string): number => at.get(item) ?? 0

export function onReaderPlace(f: (item: string, positionMs: number) => void): () => void {
  heard.add(f)
  return () => { heard.delete(f) }
}
