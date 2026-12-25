// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The worker that writes a film to this device as it comes from the server (keeper.ts starts it). A worker, because only
// there every browser lets a file be written in place, and so the page stays free. It goes on from where the file on
// this device ends.
import { goOn } from './model.ts'

export type Order = { url: string; folder: string; name: string; bytes: number }
export type Told =
  | { kind: 'got'; got: number; total: number }
  | { kind: 'done'; total: number }
  /** full: no room. status: the server's answer when it was a refusal. again: the network broke off. changed: another file than before. */
  | { kind: 'failed'; why: 'full' | 'unsupported' | 'again' | 'changed' | 'refused'; status?: number; said?: string }
  | { kind: 'stopped' }

type Handle = { getSize: () => number; truncate: (n: number) => void; write: (b: Uint8Array, o: { at: number }) => number; flush: () => void; close: () => void }
const scope = self as unknown as { onmessage: ((e: MessageEvent<Order | 'stop'>) => void) | null; postMessage: (m: Told) => void }
const stop = new AbortController()
scope.onmessage = (e) => { if (e.data === 'stop') stop.abort(); else void fetchFilm(e.data).then((m) => scope.postMessage(m)) }

const TELL_MS = 700
// Written out this often, so little is lost when the browser is closed.
const FLUSH = 16e6

async function fetchFilm(o: Order): Promise<Told> {
  let file: Handle
  try {
    const here = await (await navigator.storage.getDirectory()).getDirectoryHandle(o.folder, { create: true })
    const at = await here.getFileHandle(o.name, { create: true }) as unknown as { createSyncAccessHandle?: () => Promise<Handle> }
    if (!at.createSyncAccessHandle) return { kind: 'failed', why: 'unsupported' }
    file = await at.createSyncAccessHandle()
  } catch (e) { return { kind: 'failed', why: (e as Error).name === 'NoModificationAllowedError' ? 'again' : 'unsupported' } }
  try {
    let at = file.getSize()
    if (at > o.bytes) at = 0
    if (at === o.bytes && at > 0) return { kind: 'done', total: at }
    const answer = await fetch(o.url, { credentials: 'same-origin', cache: 'no-store', signal: stop.signal, headers: at ? { Range: `bytes=${at}-` } : {} })
    const way = goOn(at, o.bytes, { status: answer.status, range: answer.headers.get('Content-Range'), length: answer.headers.get('Content-Length') })
    if (!way || !answer.body) {
      if (answer.status === 206 || answer.status === 416) { void answer.body?.cancel(); file.truncate(0); return { kind: 'failed', why: 'changed' } }
      const said = await answer.json().catch(() => null) as { detail?: string; title?: string } | null
      return { kind: 'failed', why: answer.status >= 500 ? 'again' : 'refused', status: answer.status, said: said?.detail ?? said?.title }
    }
    at = way.at
    file.truncate(at)
    const parts = answer.body.getReader()
    let told = 0, flushed = at
    for (;;) {
      const { done, value } = await parts.read()
      if (done) break
      // Some browsers write less than asked when the room runs out, others throw.
      if (file.write(value, { at }) < value.byteLength) { stop.abort(); return { kind: 'failed', why: 'full' } }
      at += value.byteLength
      if (at - flushed > FLUSH) { file.flush(); flushed = at }
      const now = performance.now()
      if (now - told > TELL_MS) { told = now; scope.postMessage({ kind: 'got', got: at, total: way.total }) }
    }
    if (at < way.total) return { kind: 'failed', why: 'again' }
    file.flush()
    return { kind: 'done', total: at }
  } catch (e) {
    if (stop.signal.aborted) return { kind: 'stopped' }
    return { kind: 'failed', why: (e as Error).name === 'QuotaExceededError' ? 'full' : 'again' }
  } finally { try { file.flush() } catch { /* full */ } file.close() }
}
