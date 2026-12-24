// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// cutCanvasFromUpload with how much has gone, which fetch can't say and a clip of half a gigabyte needs.
import { BASE, Failed, deviceTime, noteRefusal } from '../api/http'
import type { Task } from '../api/client.generated'

export function sendClip(itemId: string, file: Blob, cut: { startMs: number; durationMs: number; crossfade: boolean }, progress: (percent: number) => void): Promise<Task> {
  const q = new URLSearchParams({ startMs: String(cut.startMs), durationMs: String(cut.durationMs), crossfade: String(cut.crossfade) })
  return new Promise((done, failed) => {
    const x = new XMLHttpRequest()
    x.open('POST', `${BASE}/items/${encodeURIComponent(itemId)}/canvas/source?${q}`)
    x.setRequestHeader('Content-Type', 'application/octet-stream')
    x.setRequestHeader('Accept', 'application/json')
    if (document.documentElement.lang) x.setRequestHeader('Accept-Language', document.documentElement.lang)
    for (const [name, value] of Object.entries(deviceTime())) x.setRequestHeader(name, value)
    x.upload.onprogress = (e) => { if (e.lengthComputable) progress(Math.round((e.loaded / e.total) * 100)) }
    x.onerror = () => failed(new Failed('unreachable', 0, ''))
    x.onload = () => {
      let said: { code?: string; title?: string; detail?: string } & Partial<Task> = {}
      try { said = JSON.parse(x.responseText) } catch { /* said nothing */ }
      if (x.status >= 200 && x.status < 300) done(said as Task)
      else noteRefusal(x.status, said.code), failed(new Failed(said.code ?? 'unknown', x.status, said.detail ?? said.title ?? ''))
    }
    x.send(file)
  })
}
