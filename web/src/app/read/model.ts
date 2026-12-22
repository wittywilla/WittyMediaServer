// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The readers' rules, apart from the pages: places in a book, pages side by side, which way a book reads.

/** Where someone is in a book with chapters, as one number "<chapter>.<fraction>", as the reader modules keep it. */
export const locator = (chapter: number, fraction: number): number =>
  chapter + Math.round(Math.min(0.9999, Math.max(0, Number.isFinite(fraction) ? fraction : 0)) * 10000) / 10000

export function fromLocator(start: number, chapters: number): { chapter: number; fraction: number } {
  const s = Number.isFinite(start) && start > 0 ? start : 0
  const chapter = Math.min(Math.floor(s), Math.max(0, chapters - 1))
  return { chapter, fraction: s >= chapters ? 0 : s - Math.floor(s) }
}

/** The pages shown together. Two-page mode keeps the cover alone, then pairs 1-2, 3-4 and so on. */
export function spread(page: number, count: number, double: boolean): number[] {
  const p = Math.min(Math.max(0, page), Math.max(0, count - 1))
  if (!double || p === 0) return [p]
  const first = p % 2 === 1 ? p : p - 1
  return first + 1 < count ? [first, first + 1] : [first]
}

export function turned(page: number, count: number, double: boolean, by: 1 | -1): number {
  const now = spread(page, count, double)
  const next = by === 1 ? now[now.length - 1] + 1 : now[0] - 1
  return next < 0 || next >= count ? now[0] : spread(next, count, double)[0]
}

const RTL = /^(ar|he|iw|fa|ur|yi|ps|dv|ug)\b/i
export const rtlLanguage = (language: string | undefined) => !!language && RTL.test(language)

/** A path a chapter names, relative to that chapter, and the place in it. */
export function resolveHref(href: string, from: string): { path: string; anchor: string } {
  try {
    const u = new URL(href, 'https://book.invalid/' + from.split('/').map(encodeURIComponent).join('/'))
    return { path: decodeURIComponent(u.pathname.slice(1)), anchor: decodeURIComponent(u.hash.slice(1)) }
  } catch { return { path: '', anchor: '' } }
}
