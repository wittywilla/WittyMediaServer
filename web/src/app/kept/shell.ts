// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The app itself, kept for the service worker (public/sw.js) once something is kept on this device: with no network its
// pages open from here, and Unreachable.tsx shows what there is to watch. The build says which files that takes
// (kept-files.json, vite.app.config.ts). They are changed as a whole: the page last, and only then the old ones go.
import { language } from '../../i18n'
import type { ServerInfo } from '../api/client.generated'
import type { NameShown } from '../ui/parts'
import { getAbout, putAbout } from './store.ts'

const SHELL = 'wms-app'
const PAGE = '/index.html'

/** How the app looked and whose it was, for a start with nobody to ask: the page's own attributes hold its theme. */
type Look = { style: string; data: Record<string, string>; className: string; server: NameShown }

async function keepLook() {
  const server = await fetch('/api/v2/server', { credentials: 'same-origin' }).then((r) => r.json() as Promise<ServerInfo>)
  const root = document.documentElement
  const { name, nameParts, mark } = server
  // The owner's own picture is one of the server's: it comes along whole.
  const picture = mark.kind === 'image' && mark.picture ? await fetch(mark.picture, { credentials: 'same-origin' }).then((r) => r.blob()).then(asData).catch(() => undefined) : undefined
  await putAbout('look', { style: root.style.cssText, data: { ...root.dataset } as Record<string, string>, className: root.className, server: { name, nameParts, mark: picture ? { ...mark, picture } : mark } } satisfies Look)
}
const asData = (b: Blob) => new Promise<string>((done, fail) => { const r = new FileReader(); r.onload = () => done(String(r.result)); r.onerror = () => fail(r.error); r.readAsDataURL(b) })

// TV mode is this device's own and puts its classes on by itself (tvmode/mode.ts).
const TV = /^(tv-mode|ten-foot|using-controller)$/

/** Puts the look back on the page, and says whose server it is. */
export async function wearLook(): Promise<NameShown | undefined> {
  const look = await getAbout<Look>('look').catch(() => undefined)
  if (!look) return undefined
  const root = document.documentElement
  if (!root.dataset.theme) { root.style.cssText = look.style; Object.assign(root.dataset, look.data); root.classList.add(...look.className.split(/\s+/).filter((c) => c && !TV.test(c))) }
  return look.server
}

type Files = { files: string[]; words: Record<string, string> }
export async function keepShell() {
  await keepLook().catch(() => {})
  const list = await fetch('/kept-files.json', { cache: 'no-cache' }).then((r) => (r.ok ? r.json() as Promise<Files> : null))
  // A server that is being worked on (vite) has no such list: there the plain page stands in.
  if (!list) return
  const page = await fetch('/', { cache: 'no-cache' })
  if (!page.ok) return
  const words = list.words[language()]
  // The faces in use: a theme's or a look's own come from /fonts/ too.
  const fonts = performance.getEntriesByType('resource').map((r) => new URL(r.name)).filter((u) => u.origin === location.origin && u.pathname.startsWith('/fonts/')).map((u) => u.pathname)
  const need = new Set([...list.files, ...(words ? [words] : []), ...fonts, '/icon.svg', '/fonts/Inter.woff2'])
  const cache = await caches.open(SHELL)
  const have = new Set((await cache.keys()).map((r) => new URL(r.url).pathname))
  // The names of the app's own files change with what is in them.
  await Promise.all([...need].filter((f) => !have.has(f)).map((f) => cache.add(f)))
  await cache.put(PAGE, page)
  for (const f of have) if (!need.has(f) && f !== PAGE) await cache.delete(f)
}
