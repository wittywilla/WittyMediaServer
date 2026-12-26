// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The website's Connect page: open a server's file, and the same web app runs against that server over an encrypted
// connection from this browser to it. The file is read here; nothing is uploaded.
import { StrictMode } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import '../styles.css'
import '../design2.css'
import '../ui/ui.css'
import './connect.css'
import { setLanguage, startingLanguage, t } from '../i18n'
import { setElsewhere } from '../elsewhere'
import { carry } from './bridge'
import { Start } from './Start'
import { workerUrl } from './trusted'
import type { Link } from './way'
import Strip from './Strip'

/** What stops this page from starting at all, said plainly. */
function cannot(): string | null {
  if (window.top !== window) return t('This page doesn’t work inside another page. Open it by itself.')
  if (!window.isSecureContext || !('serviceWorker' in navigator) || !crypto.subtle) return t('This page needs a secure address (https) and a browser that allows service workers. A private window may not.')
  if (!('RTCPeerConnection' in window)) return t('This browser can’t make a direct connection. Use the app instead.')
  return null
}

// Each server's settings in this browser are its own: all servers share this page's address.
function apartFor(server: string) {
  const prefix = `s:${server}:`
  const proto = Storage.prototype
  const { getItem, setItem, removeItem } = proto
  proto.getItem = function (key) { return getItem.call(this, prefix + key) }
  proto.setItem = function (key, value) { setItem.call(this, prefix + key, value) }
  proto.removeItem = function (key) { removeItem.call(this, prefix + key) }
}

async function worker() {
  await navigator.serviceWorker.register(workerUrl())
  await navigator.serviceWorker.ready
  if (!navigator.serviceWorker.controller) await new Promise((done) => navigator.serviceWorker.addEventListener('controllerchange', done, { once: true }))
}

async function open(link: Link, gone: Root) {
  await worker()
  carry(link)
  apartFor(link.id)
  setElsewhere()
  gone.unmount()
  document.getElementById('connect')!.remove()
  const strip = document.body.appendChild(document.createElement('div'))
  createRoot(strip).render(<StrictMode><Strip link={link} /></StrictMode>)
  // The app is served from here, and asks the server for everything else. Its address is the server's home.
  window.history.replaceState(null, '', '/')
  await import('../app/main')
}

void setLanguage(startingLanguage()).catch(() => undefined).finally(() => {
  const root = createRoot(document.getElementById('connect')!)
  const no = cannot()
  root.render(<StrictMode>{no ? <main className="cn"><div className="cn-card"><h1>{t('Connect to your server')}</h1><p role="alert">{no}</p></div></main> : <Start open={(link) => open(link, root)} />}</StrictMode>)
})
