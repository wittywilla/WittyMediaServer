// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the browser does for a page's copy, download and upload actions. The rules are plan()'s (sdui/routes.ts); this
// carries them out.

/** Asks for one file. Resolves with nothing when the person closes the box. `accept` as an input takes it. */
export function pickFile(accept: string[]): Promise<File | null> {
  return new Promise((done) => {
    const input = document.createElement('input')
    input.type = 'file'
    input.accept = accept.join(',')
    input.hidden = true
    const end = (f: File | null) => { input.remove(); done(f) }
    input.addEventListener('change', () => end(input.files?.[0] ?? null), { once: true })
    input.addEventListener('cancel', () => end(null), { once: true })
    document.body.append(input)
    input.click()
  })
}

/** Saves a file of this server's, signed in by the cookie. */
export function saveFile(url: string, filename?: string) {
  const a = document.createElement('a')
  a.href = url
  a.download = filename || ''
  a.hidden = true
  document.body.append(a)
  a.click()
  a.remove()
}

/** Puts a text on the clipboard. false: the browser can't here (a plain http address), so it is shown to copy by hand. */
export async function copyText(text: string): Promise<boolean> {
  try {
    if (!navigator.clipboard) return false
    await navigator.clipboard.writeText(text)
    return true
  } catch { return false }
}
