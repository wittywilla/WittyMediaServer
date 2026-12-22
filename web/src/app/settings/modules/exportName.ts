// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The name a download is saved under: the server's own, from Content-Disposition, never a path. Pure.

export function exportName(disposition: string | null, fallback: string): string {
  const said = disposition ?? ''
  let name = ''
  const coded = /filename\*\s*=\s*UTF-8''([^;]+)/i.exec(said)
  if (coded) { try { name = decodeURIComponent(coded[1].trim()) } catch { /* the plain one, then */ } }
  if (!name) name = /filename\s*=\s*("([^"]*)"|[^;]+)/i.exec(said)?.slice(1).reverse().find((x) => x !== undefined) ?? ''
  return name.replace(/[\\/\u0000-\u001f]/g, '').trim().slice(0, 200) || fallback
}
