// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// This browser as a device that is told things: the system's permission, the service worker (public/sw.js) and Web Push.
// The permission is only ever asked for by allow(), which a press calls.
import { elsewhere } from '../../elsewhere'
import { getNotificationDevice, setNotificationDevice, type NotificationDevice, type NotificationPermission as Said, type NotificationPushAddress } from '../api/client.generated'
import type { Http } from '../api/http'

const WORKER = '/sw.js'

/** Web Push needs a secure address, a service worker and the browser's push service. */
// Not on the Connect page: its one worker carries the requests, and a browser there is told nothing while closed.
export const pushSupported = () => !elsewhere() && typeof window !== 'undefined' && window.isSecureContext && 'serviceWorker' in navigator && 'PushManager' in window && 'Notification' in window

/** What the system says, in the server's words; null where there is nothing to ask. */
export function systemPermission(): Said | null {
  if (!pushSupported()) return null
  return Notification.permission === 'granted' ? 'allowed' : Notification.permission === 'denied' ? 'denied' : 'notAsked'
}

const bytes = (base64url: string) => Uint8Array.from(atob(base64url.replace(/-/g, '+').replace(/_/g, '/')), (c) => c.charCodeAt(0))

async function address(pushKey: string): Promise<NotificationPushAddress> {
  await navigator.serviceWorker.register(WORKER)
  const { pushManager } = await navigator.serviceWorker.ready
  const key = bytes(pushKey)
  let subscription = await pushManager.getSubscription()
  // Made for another server key (the server's data is new): no message would arrive.
  const made = subscription?.options.applicationServerKey
  if (subscription && made && new Uint8Array(made).join() !== key.join()) { await subscription.unsubscribe(); subscription = null }
  subscription ??= await pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: key })
  const { endpoint = '', keys = {} } = subscription.toJSON()
  return { kind: 'web', endpoint, p256dh: keys.p256dh, auth: keys.auth }
}

/**
 * Makes the server and this browser agree: says what the system allows and, where it does and the device is on, gives
 * the push address. Asks nothing of the person. Run at each start and after each change.
 */
export async function syncDevice(http: Http): Promise<NotificationDevice> {
  const permission = systemPermission()
  if (!permission) return getNotificationDevice(http)
  const device = await setNotificationDevice(http, { permission })
  if (permission === 'allowed' && device.on) return setNotificationDevice(http, { push: await address(device.pushKey) })
  return permission !== 'allowed' && device.push ? setNotificationDevice(http, { forgetPush: true }) : device
}

/** From a press only: asks the system, then tells the server. */
export async function allow(http: Http): Promise<NotificationDevice> {
  if (systemPermission() === 'notAsked') await Notification.requestPermission()
  return syncDevice(http)
}

async function registration() {
  return pushSupported() ? navigator.serviceWorker.getRegistration(WORKER) : undefined
}

export async function setDeviceOn(http: Http, on: boolean): Promise<NotificationDevice> {
  if (on) { await setNotificationDevice(http, { on }); return syncDevice(http) }
  const device = await setNotificationDevice(http, { on, forgetPush: true })
  await (await (await registration())?.pushManager.getSubscription())?.unsubscribe()
  return device
}

/** Takes the system's notices away: those named, all but those named (whole), and any of another profile. */
export async function clearNotices(account: string, ids: string[], others: boolean) {
  const shown = await (await registration())?.getNotifications()
  const named = new Set(ids)
  for (const notice of shown ?? []) {
    const data = notice.data as { id?: string; account?: string; expiresAt?: string } | undefined
    if (!data?.id) continue
    const over = !!data.expiresAt && Date.parse(data.expiresAt) <= Date.now()
    if (data.account !== account || over || named.has(data.id) !== others) notice.close()
  }
}
