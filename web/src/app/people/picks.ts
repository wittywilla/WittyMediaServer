// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The names ticked in a limit's genre and tag grids, apart from the page (picks.test.mjs). Names are compared whatever
// their case, and a chosen name the libraries no longer have stays listed, so that saving can't quietly lift a limit.

const low = (s: string) => s.trim().toLowerCase()

export const isPicked = (chosen: string[], name: string) => chosen.some((c) => low(c) === low(name))

/** Every name to draw a tick for: what the libraries have, then what is chosen beside that. */
export function offered(known: string[], chosen: string[]): string[] {
  const out: string[] = []
  for (const name of [...known, ...chosen]) if (name.trim() && !isPicked(out, name)) out.push(name.trim())
  return out.sort((a, b) => a.localeCompare(b))
}

export function picked(chosen: string[], name: string, on: boolean): string[] {
  const others = chosen.filter((c) => low(c) !== low(name))
  return on && name.trim() ? [...others, name.trim()] : others
}
