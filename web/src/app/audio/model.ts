// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The rules of listening to a book. Pure.

export type Span = { startMs: number; endMs: number }

/** The file after this one, or undefined at the end of the book. */
export const nextFile = (files: string[], id: string): string | undefined => {
  const at = files.indexOf(id)
  return at < 0 ? undefined : files[at + 1]
}

/** Where the chapter around this time ends; Infinity where the end of the file is the end of the chapter. */
export const chapterEnd = (chapters: Span[], ms: number): number =>
  chapters.find((c) => ms >= c.startMs && ms < c.endMs)?.endMs ?? Infinity
