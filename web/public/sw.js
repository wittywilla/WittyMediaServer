// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The service worker: Web Push and the no-network page. It shows the server's messages (NotificationPush,
// api/client/notifications.yaml) as the system's notices and passes presses on to the app. The only thing it keeps or
// serves is the page the app wrote for when the server can't be reached (src/app/offlinePage.ts).

const API = '/api/v2/me/notifications'
const LATER_MIN = 60

const call = (method, path, body) => fetch(API + path, {
  method, credentials: 'same-origin', headers: body ? { 'Content-Type': 'application/json' } : {}, body: body ? JSON.stringify(body) : undefined,
}).catch(() => undefined)

const windows = () => self.clients.matchAll({ type: 'window', includeUncontrolled: true })

self.addEventListener('install', () => self.skipWaiting())

// A page that can't be fetched at all says so in the app's own words instead of the browser's. Everything else goes
// to the network untouched.
self.addEventListener('fetch', (event) => {
  if (event.request.mode !== 'navigate') return
  event.respondWith(fetch(event.request).catch(async (error) => {
    const kept = await caches.match('/offline.html', { cacheName: 'wms-offline' })
    if (kept) return kept
    throw error
  }))
})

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
    actions: n.actions.map((a) => ({ action: a.kind, title: a.title })),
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
    const open = await windows()
    const client = open.find((c) => c.focused) || open.find((c) => c.visibilityState === 'visible') || open[0]
    if (client) {
      await client.focus().catch(() => {})
      client.postMessage({ type: 'wms-press', action, notice })
      return
    }
    const chosen = (notice.actions || []).find((a) => a.kind === action)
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
