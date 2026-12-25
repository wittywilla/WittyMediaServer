// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The app's requests, carried: the worker (public-connect/sw.js) hands this page each request to /api/ that this page
// made, and the page asks the server over its connection and gives the answer back piece by piece, as fast as the
// worker takes it.
import type { Link } from './way'
import { whole } from './way'

type Asked = { type: 'wms-ask'; method: string; path: string; headers: string[]; body?: ArrayBuffer }

// Never passed on: what only a browser and its own server say to each other, and anything that would sign in.
const NOT_SENT = new Set(['cookie', 'authorization', 'host', 'origin', 'referer', 'connection', 'upgrade', 'transfer-encoding', 'content-length'])
// Where an answer may carry a new sign-in for this device.
const SIGNS_IN = /^\/api\/v2\/(sessions|sessions\/switch|setup\/account|pairings\/redeem|pairings\/prove)$/

const kept = (headers: string[]) => {
  const out: string[] = []
  for (let i = 0; i + 1 < headers.length; i += 2) if (!NOT_SENT.has(headers[i].toLowerCase())) out.push(headers[i], headers[i + 1])
  return out
}

async function answer(link: Link, q: Asked, port: MessagePort) {
  if (!q.path.startsWith('/api/')) throw new Error('not the server’s')
  const a = await link.ask(q.method, q.path, kept(q.headers), q.body ? new Uint8Array(q.body) : undefined)
  const head = { status: a.status, headers: a.headers }
  if (q.method === 'POST' && a.status < 300 && SIGNS_IN.test(q.path.split('?')[0])) {
    const body = await whole(a)
    const token = (JSON.parse(body || '{}') as { token?: string }).token
    if (token) await link.signedIn(token)
    const bytes = new TextEncoder().encode(body)
    // Whole, in one message.
    port.postMessage({ ...head, headers: without(a.headers, 'content-length'), whole: bytes }, [bytes.buffer])
    return
  }
  port.onmessage = async (e: MessageEvent<{ more?: boolean; stop?: boolean }>) => {
    if (e.data.stop) { await a.stop(); return }
    try {
      const piece = await a.next()
      if (piece) port.postMessage({ piece }, [piece.buffer])
      else port.postMessage({ end: true })
    } catch (err) { port.postMessage({ failed: String(err) }) }
  }
  port.postMessage(head)
}

const without = (headers: string[], name: string) => headers.filter((_, i) => headers[i - (i % 2)].toLowerCase() !== name)

/** Starts answering the worker. Only the worker that controls this page is heard. */
export function carry(link: Link) {
  navigator.serviceWorker.addEventListener('message', (e: MessageEvent<Asked>) => {
    if (e.data?.type !== 'wms-ask' || e.source !== navigator.serviceWorker.controller) return
    const port = e.ports[0]
    answer(link, e.data, port).catch((err) => port.postMessage({ failed: String(err) }))
  })
  navigator.serviceWorker.startMessages()
}
