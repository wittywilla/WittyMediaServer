// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The Connect page's service worker. A request to /api/ that one of our own pages made goes to THAT page, which asks
// the server over its connection (src/connect/bridge.ts). Nothing of an answer is kept, and nothing of the server's is
// ever run: the answer is built again here, with a type from a list.

// The same as in _headers: the worker puts it on every page it serves.
const POLICY = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; font-src 'self'; img-src 'self' blob: data:; media-src 'self' blob:; connect-src 'self'; worker-src 'self'; manifest-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'; require-trusted-types-for 'script'; trusted-types witty"

const TYPES = /^(application\/(json|problem\+json|octet-stream|vnd\.apple\.mpegurl|x-mpegurl|ttml\+xml)|text\/(vtt|event-stream)|audio\/[\w.+-]+|video\/[\w.+-]+|image\/(png|jpeg|webp|gif|avif|bmp|x-icon|vnd\.microsoft\.icon|svg\+xml))\s*(;.*)?$/i
const COPIED = new Set(['content-length', 'content-range', 'accept-ranges', 'etag', 'retry-after', 'x-request-id'])
const STATUS = (s) => s === 200 || s === 201 || s === 202 || s === 204 || s === 206 || s === 304 || (s >= 400 && s < 600)

self.addEventListener('install', () => self.skipWaiting())
self.addEventListener('activate', (event) => event.waitUntil(self.clients.claim()))

self.addEventListener('fetch', (event) => {
  const request = event.request
  const url = new URL(request.url)
  if (url.origin !== self.location.origin) return
  if (url.pathname.startsWith('/api/')) {
    // Another site's form or link arrives as a navigation: it never reaches the server.
    event.respondWith(request.mode === 'navigate' ? plain(404) : carried(event, url))
    return
  }
  if (request.mode === 'navigate') event.respondWith(page())
})

const plain = (status) => new Response(null, { status, headers: { 'X-Content-Type-Options': 'nosniff', 'Content-Security-Policy': POLICY } })

async function page() {
  const got = await fetch('/index.html', { cache: 'no-cache' })
  const headers = new Headers(got.headers)
  headers.set('Content-Security-Policy', POLICY)
  headers.set('X-Content-Type-Options', 'nosniff')
  headers.set('Referrer-Policy', 'no-referrer')
  return new Response(got.body, { status: got.status, headers })
}

async function carried(event, url) {
  const request = event.request
  // The very page that asked, never "any" page: two tabs can be on two servers.
  const client = event.clientId ? await self.clients.get(event.clientId) : undefined
  if (!client || new URL(client.url).origin !== self.location.origin) return plain(403)
  const headers = []
  for (const [name, value] of request.headers) headers.push(name, value)
  const body = request.method === 'GET' || request.method === 'HEAD' ? undefined : await request.arrayBuffer()
  const { port1: port, port2 } = new MessageChannel()
  let heard
  const next = () => new Promise((done) => { heard = done })
  port.onmessage = (e) => { const done = heard; heard = undefined; if (done) done(e.data) }
  const first = next()
  client.postMessage({ type: 'wms-ask', method: request.method, path: url.pathname + url.search, headers, body }, body ? [port2, body] : [port2])
  const head = await first
  if (head.failed || !STATUS(head.status)) { port.postMessage({ stop: true }); return plain(502) }

  const out = new Headers({ 'Cache-Control': 'no-store', 'X-Content-Type-Options': 'nosniff', 'Content-Security-Policy': "default-src 'none'; sandbox" })
  for (let i = 0; i + 1 < head.headers.length; i += 2) {
    const name = head.headers[i].toLowerCase()
    const value = head.headers[i + 1]
    if (COPIED.has(name)) out.set(name, value)
    else if (name === 'content-type' && TYPES.test(value)) out.set(name, value)
  }
  if (head.status === 204 || head.status === 304 || request.method === 'HEAD') { port.postMessage({ stop: true }); return new Response(null, { status: head.status, headers: out }) }
  if (head.whole) return new Response(head.whole, { status: head.status, headers: out })
  const stream = new ReadableStream({
    async pull(controller) {
      const answer = next()
      port.postMessage({ more: true })
      const got = await answer
      if (got.piece) controller.enqueue(got.piece)
      else if (got.end) controller.close()
      else controller.error(new Error(got.failed))
    },
    cancel() { port.postMessage({ stop: true }) },
  })
  return new Response(stream, { status: head.status, headers: out })
}
