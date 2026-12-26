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

const head = (headers: string[], name: string) => headers.find((_, i) => i % 2 === 1 && headers[i - 1].toLowerCase() === name)
const TRIES = 4

/**
 * What only reads goes on where it stopped when the way under it changes: from the relay to the straight one, or from
 * one network to another. It is the same file still when its size and mark are the same.
 */
async function steady(link: Link, path: string, headers: string[]) {
  let tries = 0
  const ask = async (extra: string[] = []) => {
    const plain = extra.length ? without(headers, 'range') : headers
    for (;;) {
      try { return await link.ask('GET', path, [...plain, ...extra]) } catch (e) {
        if (++tries >= TRIES) throw e
        await new Promise((done) => setTimeout(done, 300 * tries))
      }
    }
  }
  let a = await ask()
  const first = a
  const part = /^bytes (\d+)-(\d+)\/(.+)$/.exec(head(a.headers, 'content-range') ?? '')
  const size = Number(head(a.headers, 'content-length') ?? NaN)
  const [from, to, all] = part ? [Number(part[1]), Number(part[2]), part[3]] : [0, size - 1, String(size)]
  const mark = head(a.headers, 'etag')
  const parts = (part || head(a.headers, 'accept-ranges') === 'bytes') && to >= from && !head(a.headers, 'content-encoding')
  let got = 0
  const again = async (why: unknown) => {
    if (++tries >= TRIES) throw why
    if (!got) { const b = await ask(); if (b.status !== first.status) throw why; return b }
    if (!parts) throw why
    const b = await ask(['range', `bytes=${from + got}-${to}`])
    if (b.status !== 206 || head(b.headers, 'content-range') !== `bytes ${from + got}-${to}/${all}` || head(b.headers, 'etag') !== mark) { await b.stop(); throw why }
    return b
  }
  return {
    status: first.status, headers: first.headers,
    async next() {
      for (;;) {
        // All of it came: its end may be lost with the way, and there is nothing left to ask for.
        if (parts && from + got > to) return undefined
        try {
          const piece = await a.next()
          if (piece) { got += piece.length; tries = 0 }
          return piece
        } catch (e) { a = await again(e) }
      }
    },
    stop: () => a.stop(),
  }
}

async function answer(link: Link, q: Asked, port: MessagePort) {
  if (!q.path.startsWith('/api/')) throw new Error('not the server’s')
  const a = q.method === 'GET' ? await steady(link, q.path, kept(q.headers)) : await link.ask(q.method, q.path, kept(q.headers), q.body ? new Uint8Array(q.body) : undefined)
  const top = { status: a.status, headers: a.headers }
  if (q.method === 'POST' && a.status < 300 && SIGNS_IN.test(q.path.split('?')[0])) {
    const body = await whole(a)
    const token = (JSON.parse(body || '{}') as { token?: string }).token
    if (token) await link.signedIn(token)
    const bytes = new TextEncoder().encode(body)
    // Whole, in one message.
    port.postMessage({ ...top, headers: without(a.headers, 'content-length'), whole: bytes }, [bytes.buffer])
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
  port.postMessage(top)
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
