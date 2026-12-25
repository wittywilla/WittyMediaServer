// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The service worker: Web Push and the no-network page. It shows the server's messages (NotificationPush,
// api/client/notifications.yaml) as the system's notices and passes presses on to the app. What it serves is what the app
// put aside for when the server can't be reached: a page that says so (src/app/offlinePage.ts), or, where titles are kept
// on this device, the app itself (src/app/kept/shell.ts). It fetches and keeps nothing by itself.

const API = '/api/v2/me/notifications'
const LATER_MIN = 60

const call = (method, path, body) => fetch(API + path, {
  method, credentials: 'same-origin', headers: body ? { 'Content-Type': 'application/json' } : {}, body: body ? JSON.stringify(body) : undefined,
}).catch(() => undefined)

const windows = () => self.clients.matchAll({ type: 'window', includeUncontrolled: true })

self.addEventListener('install', () => self.skipWaiting())

// A page that can't be fetched at all: the app from this device where it is kept, else the page that says so in the
// app's own words. On a network that answers nothing the app doesn't wait for long.
const WAIT_MS = 6000
const kept = (name, cacheName) => caches.match(name, { cacheName })
// An address the app draws itself: not the API's and not a file's.
const isPage = (path) => !/^\/api(\/|$)/.test(path) && !path.split('/').pop().includes('.')

async function page(request) {
  const app = isPage(new URL(request.url).pathname) ? await kept('/index.html', 'wms-app') : undefined
  const limit = new AbortController()
  // Only the wait for the answer is limited: once it begins, the page takes the time it takes.
  const timer = app && setTimeout(() => limit.abort(), WAIT_MS)
  try {
    return await (app ? fetch(request, { signal: limit.signal }) : fetch(request))
  } catch (error) {
    const own = app || await kept('/offline.html', 'wms-offline')
    if (own) return own
    throw error
  } finally { clearTimeout(timer) }
}

self.addEventListener('fetch', (event) => {
  const { request } = event
  if (request.mode === 'navigate') { event.respondWith(page(request)); return }
  // The app's own files, whose names change with what is in them: from this device where they are kept.
  const url = new URL(request.url)
  if (request.method !== 'GET' || url.origin !== self.location.origin || !/^\/(assets|fonts)\/|^\/icon\.svg$/.test(url.pathname)) return
  event.respondWith(kept(url.pathname, 'wms-app').then((file) => file || fetch(request)))
})

// Which button was pressed: several answers are all of one kind, so theirs is part of it.
const pressed = (a) => (a.kind === 'answer' ? 'answer:' + a.answer : a.kind)

self.addEventListener('push', (event) => event.waitUntil((async () => {
  let message = null
  try { message = event.data.json() } catch { return }
  const shown = await self.registration.getNotifications()
  for (const notice of shown) if (notice.data && message.gone.includes(notice.data.id)) notice.close()
  if (self.navigator.setAppBadge) await (message.unread ? self.navigator.setAppBadge(message.unread) : self.navigator.clearAppBadge()).catch(() => {})
  const open = await windows()
  for (const client of open) client.postMessage({ type: 'wms-push', version: message.version })
  const n = message.notification
  if (!n) return
  // A window that is being looked at draws its own card. A test (id 0) is in no list, so the system shows it.
  const looked = open.some((c) => c.visibilityState === 'visible')
  if (looked && n.id !== '0' && n.show !== 'quiet') return
  // A browser can't tell a locked screen from an open one: the server has already put lockTitle in title's place.
  const covered = n.lockTitle !== undefined
  await self.registration.showNotification(n.title, {
    body: covered ? undefined : n.body,
    tag: 'wms-' + message.account + '-' + n.id,
    renotify: n.show === 'alert',
    silent: n.show !== 'alert',
    requireInteraction: n.urgent,
    icon: !covered && n.picture ? '/api/v2/pictures/' + encodeURIComponent(n.picture) : '/icon-192.png',
    badge: '/icon-192.png',
    dir: 'auto',
    timestamp: Date.parse(n.createdAt) || Date.now(),
    actions: n.actions.map((a) => ({ action: pressed(a), title: a.title })),
    data: { id: n.id, account: message.account, server: message.server, link: n.link, item: n.item, actions: n.actions, expiresAt: n.expiresAt },
  })
})()))

self.addEventListener('notificationclick', (event) => {
  const notice = event.notification.data
  const action = event.action || 'open'
  event.notification.close()
  if (!notice) return
  event.waitUntil((async () => {
    const id = encodeURIComponent(notice.id)
    if (action === 'later') { await call('POST', '/' + id + '/later', { minutes: LATER_MIN }); return }
    if (action === 'dismiss') { await call('DELETE', '/' + id); return }
    // A parent's answer to a child needs no window.
    if (action.startsWith('answer:')) { await call('POST', '/' + id + '/answer', { answer: action.slice(7) }); return }
    const open = await windows()
    const client = open.find((c) => c.focused) || open.find((c) => c.visibilityState === 'visible') || open[0]
    if (client) {
      await client.focus().catch(() => {})
      client.postMessage({ type: 'wms-press', action, notice })
      return
    }
    const chosen = (notice.actions || []).find((a) => pressed(a) === action)
    const item = (chosen && chosen.item) || notice.item
    const link = (chosen && chosen.link) || notice.link
    const to = action === 'play' && item ? '/play/' + encodeURIComponent(item) : link && link.startsWith('/') && !link.startsWith('//') ? link : '/'
    await Promise.all([self.clients.openWindow(to), notice.id === '0' ? null : call('POST', '/read', { ids: [notice.id] })])
  })())
})

// Swiped away: gone on every device.
self.addEventListener('notificationclose', (event) => {
  const notice = event.notification.data
  if (notice && notice.id !== '0') event.waitUntil(call('DELETE', '/' + encodeURIComponent(notice.id)))
})

// The push service gave up the old address: a new one, told to the server.
self.addEventListener('pushsubscriptionchange', (event) => {
  const options = event.oldSubscription && event.oldSubscription.options
  if (!options) return
  event.waitUntil((async () => {
    const made = await self.registration.pushManager.subscribe(options)
    const { endpoint, keys } = made.toJSON()
    await call('PUT', '/device', { push: { kind: 'web', endpoint, p256dh: keys.p256dh, auth: keys.auth } })
  })())
})
