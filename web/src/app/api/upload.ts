// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A file sent for an `upload` action (WittyModule docs/screens/admin-screens.md): its bytes as they are to
// POST /api/v2/uploads?action=<screen>/<name>, answered with an ID that belongs to that action and person, is used once
// and lasts an hour. XMLHttpRequest, not fetch: only it says how much has been sent.

import { BASE, Failed, noteRefusal } from './http.ts'

export const uploadPath = (screen: string, name: string) => `${BASE}/uploads?action=${encodeURIComponent(screen)}/${encodeURIComponent(name)}`

export function sendUpload(screen: string, name: string, file: Blob, told: Told = {}): Promise<string> {
  return sendFile(uploadPath(screen, name), file, told)
}

type Told = { progress?: (part: number) => void; signal?: AbortSignal }

/** A file posted as it is to an address that answers `{ id }`, saying how much has gone. */
export function sendFile(path: string, file: Blob, told: Told = {}): Promise<string> {
  return new Promise((done, fail) => {
    const x = new XMLHttpRequest()
    x.open('POST', path)
    x.setRequestHeader('Accept', 'application/json')
    x.setRequestHeader('Content-Type', 'application/octet-stream')
    x.upload.onprogress = (e) => { if (e.lengthComputable && e.total > 0) told.progress?.(e.loaded / e.total) }
    x.onload = () => {
      let said: { id?: unknown; code?: string; title?: string; detail?: string; fix?: string } = {}
      try { said = JSON.parse(x.responseText) || {} } catch { /* a proxy's own page */ }
      if (x.status >= 200 && x.status < 300 && typeof said.id === 'string' && said.id) done(said.id)
      else noteRefusal(x.status, said.code), fail(new Failed(said.code ?? 'unknown', x.status, said.detail ?? said.title ?? '', { fix: said.fix }))
    }
    x.onerror = () => fail(new Failed('unreachable', 0, ''))
    x.onabort = () => fail(new DOMException('', 'AbortError'))
    told.signal?.addEventListener('abort', () => x.abort(), { once: true })
    x.send(file)
  })
}
