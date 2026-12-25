// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the app says with no network. It is written here, in the person's language, with the colors on the screen and
// the server's name as it is drawn, and kept for the service worker (public/sw.js), which shows it when a page can't
// be fetched.
import { partStyle } from '../brandStyle.ts'
import { elsewhere } from '../elsewhere'
import { t } from '../i18n'
import type { ServerInfo } from './api/client.generated'
import { keptHere } from './kept/flag'
import { styled } from './ui/parts'

export const OFFLINE_CACHE = 'wms-offline'
export const OFFLINE_PAGE = '/offline.html'

const esc = (s: string) => s.replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`)

/** The server's name in its parts, each in the color it has in the theme that is worn. */
async function brand(): Promise<string> {
  // Without an answer this fails, and what was kept before stays as it is.
  const server = await fetch('/api/v2/server', { credentials: 'same-origin' }).then((r) => r.json() as Promise<ServerInfo>)
  if (!server.nameParts?.length) return esc(server.name || document.title)
  // Drawn once out of sight, so the theme's colors are read as the browser works them out.
  const probe = document.body.appendChild(document.createElement('span'))
  probe.hidden = true
  const html = styled(server.nameParts).map((p) => {
    const part = probe.appendChild(document.createElement('span'))
    const accent = p.color?.kind === 'accent'
    Object.assign(part.style, accent ? { color: 'var(--accent-text, var(--accent))' } : partStyle(p.color))
    const gradient = part.style.backgroundImage
    const color = gradient ? `background-image:${gradient};-webkit-background-clip:text;background-clip:text;color:transparent` : `color:${getComputedStyle(part).color}`
    return `<span style="${esc(color)};font-weight:${p.bold ? 700 : 600}">${esc(p.text)}</span>`
  }).join('')
  probe.remove()
  return html
}

function page(name: string): string {
  const root = getComputedStyle(document.documentElement), body = getComputedStyle(document.body)
  const of = (name: string, otherwise: string) => esc(root.getPropertyValue(name).trim() || otherwise)
  const { lang, dir } = document.documentElement
  return `<!doctype html><html lang="${esc(lang)}" dir="${esc(dir || 'ltr')}"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1,viewport-fit=cover"><title>${esc(document.title)}</title>
<style>body{margin:0;min-height:100vh;min-height:100dvh;display:grid;place-content:center;justify-items:center;gap:1rem;padding:2rem;box-sizing:border-box;text-align:center;background:${esc(body.backgroundColor)};color:${esc(body.color)};font:1rem/1.5 system-ui,sans-serif}
h1{margin:0;font-size:1.5rem}p{margin:0;max-width:28rem}a{display:inline-flex;align-items:center;min-height:44px;padding:0 1.5rem;border-radius:999px;background:${of('--accent', '#6c4bff')};color:${of('--on-accent', '#fff')};font-weight:600;text-decoration:none}a:focus-visible{outline:3px solid ${of('--focus', '#fff')};outline-offset:3px}</style>
<p dir="auto">${name}</p><h1>${esc(t('Your server can’t be reached'))}</h1><p>${esc(t('Check that this device is on the network and that the server is running. This page opens the app again by itself.'))}</p><a href="" autofocus>${esc(t('Try again'))}</a>
<script>addEventListener('online',function(){location.reload()});setInterval(function(){fetch('/offline-check',{method:'HEAD',cache:'no-store'}).then(function(){location.reload()},function(){})},10000)</script></html>`
}

/**
 * Puts the service worker in and gives it the page. Needs a secure address; without one nothing happens. Where something
 * is kept on this device (or is about to be: `watching`), the app itself comes along, to play it (kept/shell.ts).
 */
export async function keepOfflinePage(watching = keptHere()): Promise<void> {
  if (elsewhere() || !window.isSecureContext || !('serviceWorker' in navigator) || !('caches' in window)) return
  await navigator.serviceWorker.register('/sw.js')
  const cache = await caches.open(OFFLINE_CACHE)
  await cache.put(OFFLINE_PAGE, new Response(page(await brand()), { headers: { 'Content-Type': 'text/html; charset=utf-8' } }))
  if (watching) await (await import('./kept/shell')).keepShell()
}
