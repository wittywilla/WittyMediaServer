// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The rules of share links, apart from the pages (links.test.mjs).

/** How long a link can last, in days, and the words for it. 0 is no end. */
export const DAYS = [1, 7, 30, 365, 0] as const

/** The page a link opens: what is sent to someone. */
export const linkOf = (origin: string, secret: string) => `${origin}/s/${encodeURIComponent(secret)}`

/** The secret in an address, when it is a share link's. */
export function secretIn(pathname: string): string | null {
  const m = /^\/s\/([^/]+)\/?$/.exec(pathname)
  if (!m) return null
  try { return decodeURIComponent(m[1]) } catch { return null }
}

/** Where someone makes a link: to one title, or to several together. */
export const sharePath = (ids: string[], title?: string) => `/share/${ids.map(encodeURIComponent).join(',')}${title ? '?' + new URLSearchParams({ title }) : ''}`

/** The titles an address of sharePath names, each once. */
export function idsIn(param: string | undefined): string[] {
  return [...new Set((param ?? '').split(',').map((s) => s.trim()).filter((s) => /^\d{1,20}$/.test(s)))]
}

/** Whether an address only works inside the home: this computer, a private network's address or a name no outside
    computer knows. */
export function homeOnly(hostname: string): boolean {
  const h = hostname.toLowerCase().replace(/^\[|\]$/g, '').replace(/\.$/, '')
  if (h.includes(':')) return h === '::1' || /^(f[cd]|fe[89ab])/.test(h)
  if (/^\d+\.\d+\.\d+\.\d+$/.test(h)) return /^(10|127)\.|^192\.168\.|^169\.254\.|^172\.(1[6-9]|2\d|3[01])\.|^100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7])\./.test(h)
  return !h.includes('.') || /\.(local|lan|home|internal|localhost|home\.arpa)$/.test(h)
}
