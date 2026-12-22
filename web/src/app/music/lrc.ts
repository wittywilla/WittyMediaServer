// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Lyrics as text with a time before each line, for correcting them. Pure.

const two = (n: number) => String(n).padStart(2, '0')

/** [mm:ss.cc] */
export function stamp(ms: number): string {
  const cs = Math.max(0, Math.round(ms / 10))
  return `[${two(Math.floor(cs / 6000))}:${two(Math.floor(cs / 100) % 60)}.${two(cs % 100)}]`
}

export const lrcOf = (lines: readonly { atMs: number; text: string }[]) => lines.map((l) => stamp(l.atMs) + l.text).join('\n')

/** The words of each line, without times or tags, blank lines left out. */
export const bareLines = (text: string) => text.split('\n').map((l) => l.replace(/^(\s*\[[^\]]*\])+/, '').trim()).filter(Boolean)
