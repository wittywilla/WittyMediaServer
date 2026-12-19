// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Draws a golden case's document with the app's own page, components and styles. What was drawn is read by read.ts.
// window.sduiCase(document) is what scripts/test-screens.mjs calls for each case; it answers with the layout as read.
import { useMemo, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { flushSync } from 'react-dom'
import { MemoryRouter } from 'react-router-dom'
// The app's styles, in the order main.tsx has them.
import '../../src/pages/setup/setup.css'
import '../../src/pages/pair.css'
import { findNode, PageView } from '../../src/sdui/PageView'
import '../../src/styles.css'
import '../../src/design2.css'
import '../../src/finish.css'
import '../../src/bidi.css'
import '../../src/player.css'
import '../../src/player/bar.css'
import '../../src/oobe.css'
import '../../src/shell.css'
import '../../src/ui/ui.css'
import '../../src/audio.css'
import '../../src/pages/settings/settings.css'
import '../../src/tvmode/tvmode.css'
import { AppContext } from '../../src/state'
import { setTvMode } from '../../src/tvmode/mode'
import type { Device } from '../../src/sdui/device'
import { buildPage, moreOf, sideMargin } from '../../src/sdui/model'
import type { Action, Document, Menu } from '../../src/sdui/screens'
import { AudioProvider } from '../../src/audio/player'
import { SduiHostProvider, setAddresses, type SduiHost } from '../../src/sdui/host'
import { setCommandSpecs } from '../../src/sdui/routes'
import { readPage } from './read'
import { setWire, type Wire } from '../../src/sdui/client'
import { currentDevice } from '../../src/sdui/useDevice'
import { SessionProvider } from '../../src/app/session'
import { ScreenRoute } from '../../src/app/screens/ScreenRoute'
import { AppSduiHost } from '../../src/app/screens/host'
import ServerFrame from '../../src/app/screens/ServerFrame'
import type { Shell } from '../../src/sdui/screens'
import FrameView from '../../src/sdui/frame/FrameView'
import { hrefFor } from '../../src/sdui/frame/act'
import { currentPlace, setCorner } from '../../src/sdui/frame/corner'
import type { Scene } from '../../src/sdui/frame/scene'
import { readFrame } from './frame'
import { lettersReady, measure } from '../../src/sdui/frame/inputs'
import { useFrame } from '../../src/sdui/frame/useFrame'
import { Route, Routes } from 'react-router-dom'
import { PlayerHost } from '../../src/app/player/PlayerHost'
import PlayRoute from '../../src/app/player/PlayRoute'
// The test build of the frame (scripts/frame-wasm.mjs --golden): Frame.golden and goldenDocument.
import * as golden from 'frame-golden/witty_screens.js'

// What a press did, for the reader: an action the page was asked to run.
const done: Action[] = []
// The server's name, coloured by hand (one part in the accent, one in a fixed colour): the frame must keep its colours.
const NAME_PARTS = [{ text: 'Te', color: { kind: 'accent' as const } }, { text: 'st', color: { kind: 'static' as const, hex: '#3366cc' } }]
let appDoc: Document | null = null
const asked: { path: string; body: { width?: number; height?: number } }[] = []
let appMenu: Menu | null = null
// The fake playback routes, while sduiPlay runs.
let playing: ((path: string, method: string, body: unknown, json: (v: unknown, status?: number) => Response, url: string) => Response | Promise<Response>) | null = null
// The page's personal changes it saved (the Dock's View keeps a grid's way of showing there), for the reader too.
let saved = 0
const acted = { take: () => { const a = done.at(-1); done.length = 0; return a }, saved: () => { const n = saved; saved = 0; return n > 0 } }
// There is no server: the page's personal changes are read as none and saved as asked.
const fetched = window.fetch.bind(window)
window.fetch = async (input, init) => {
  const url = typeof input === 'string' ? input : input instanceof URL ? input.href : input.url
  if (/\/personal(\?|$)/.test(url)) {
    if ((init?.method || 'GET').toUpperCase() === 'PUT') saved++
    return new Response(JSON.stringify({ editable: true, personal: {} }), { status: 200, headers: { 'Content-Type': 'application/json' } })
  }
  // The app's own server, for sduiAppCase: who it is, nobody signed in, no libraries, and the case's page.
  if (url.startsWith('/api/v2/')) {
    const path = url.split('?')[0]
    const json = (v: unknown, status = 200, headers: Record<string, string> = {}) => new Response(JSON.stringify(v), { status, headers: { 'Content-Type': 'application/json', ...headers } })
    if (path === '/api/v2/server') return json({ product: 'WittyMediaServer', name: 'Test', nameParts: NAME_PARTS, mark: { kind: 'letter', shown: 'T' }, id: 't', api: 'v2', setupRequired: false })
    if (path === '/api/v2/libraries') return json({ libraries: [] })
    if (path === '/api/v2/menu' && appMenu) { asked.push({ path, body: JSON.parse(String(init?.body || '{}')) }); return json(appMenu, 200, { ETag: '"menu"' }) }
    if (playing && /^\/api\/v2\/(items|playbacks|queue)(\/|$)/.test(path)) return playing(path, (init?.method || 'GET').toUpperCase(), init?.body ? JSON.parse(String(init.body)) : undefined, json, url)
    if (path.startsWith('/api/v2/screens/') && appDoc) { asked.push({ path, body: JSON.parse(String(init?.body || '{}')) }); return json(appDoc, 200, { ETag: '"case"' }) }
    // Anything else, such as a section's further items, is still on its way when the page is read; the straight pass
    // (DirectPage) shows the same section as busy.
    return new Promise<Response>(() => {})
  }
  return fetched(input, init)
}

// The renderer's wire for the straight pass: plain requests to this page's own server, which finds nothing but the
// personal answers above. (sduiAppCase's app sets its own, so each pass sets the one it needs.)
const testWire: Wire = {
  ask: async (method, path, opts = {}) => {
    const r = await fetch(path, { method, headers: { 'Content-Type': 'application/json', ...opts.headers }, body: opts.body === undefined ? undefined : JSON.stringify(opts.body), signal: opts.signal })
    const text = await r.text()
    return { status: r.status, etag: r.headers.get('ETag') || '', data: text ? JSON.parse(text) : null }
  },
  who: () => '', page: (p) => ({ method: 'GET', path: '/none/' + p }), diff: null, menu: () => ({ method: 'GET', path: '/none/menu' }),
  menuPersonal: '/none/menu/personal', personalBody: (p) => p,
}

const deviceOf = (doc: Document): Device => {
  const ff = doc.layout?.formFactor || 'web'
  return { platform: 'web', formFactor: ff, locale: 'en', views: [], capabilities: ff === 'phone' || ff === 'tablet' ? ['touch'] : ['pointer', 'keyboard'] }
}

// A server lists the commands of the modules it has, and the golden cases use some. Each is known here, so that it can be pressed.
const commandsIn = (v: unknown, out = new Set<string>()): Set<string> => {
  if (v && typeof v === 'object') { const o = v as Record<string, unknown>; if (typeof o.op === 'string') out.add(o.op); Object.values(o).forEach((x) => commandsIn(x, out)) }
  return out
}

const app = { libraries: [], user: null, brandName: '', brandColouring: 'auto', refreshLibraries: async () => {}, setUser: () => {} } as unknown as React.ContextType<typeof AppContext>
// Nobody signed in, no libraries, nothing playing: a golden case draws the document alone.
const host: SduiHost = { user: null, libraries: [], who: '', audio: { current: null, playing: false } }
setAddresses({ media: (p) => p, poster: (id, w) => `/api/items/${encodeURIComponent(id)}/poster?w=${w}`, origin: () => window.location.origin })
const root = createRoot(document.getElementById('root')!)
let n = 0

async function sduiCase(doc: Document) {
  const layout = buildPage(doc).layout
  const tv = layout.formFactor === 'tv'
  localStorage.clear()
  setWire(testWire)
  setTvMode(tv)
  setCommandSpecs([...commandsIn(doc.root)].map((op) => ({ op, method: 'POST', path: '/api/v1/x' })))
  const handlers = {
    act: (a: Action | undefined) => { if (a) done.push(a) },
    more: () => {}, busy: () => false, failed: () => false, menu: () => {},
    setQuery: (q: Record<string, string>) => { done.push({ type: 'query', params: q } as unknown as Action) },
  }
  // The app's frame around a page is not part of it, so there is none here: the page's own side margins take its place.
  flushSync(() => root.render(
    <MemoryRouter key={++n}>
      <AppContext.Provider value={app}><AudioProvider><SduiHostProvider value={host}>
        <main className="content" id="main" style={{ padding: `0 ${sideMargin(layout)}px`, margin: 0, maxWidth: 'none' }}>
          <PageView doc={doc} device={deviceOf(doc)} handlers={handlers} />
        </main>
      </SduiHostProvider></AudioProvider></AppContext.Provider>
    </MemoryRouter>,
  ))
  await document.fonts.ready
  await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))
  return readPage(doc, acted)
}

// A golden frame, laid out by witty-screens' Frame in its test build (WebAssembly, measuring with the page's own
// letters, as the app does) and drawn with the app's frame painter. scripts/test-screens.mjs calls it with the
// golden frame and the golden case it names; it answers with the frame as the browser drew it.
let ready: Promise<unknown> | null = null
async function sduiFrame(frameCase: { state: unknown; rightToLeft?: boolean }, pageCase: unknown) {
  ready ||= Promise.all([golden.default(), lettersReady()])
  await ready
  localStorage.clear()
  setTvMode(false)
  const json = JSON.stringify(frameCase)
  const frame = golden.Frame.golden(json, measure)
  const doc = golden.goldenDocument(json, pageCase ? JSON.stringify(pageCase) : '')
  const state = JSON.stringify(frameCase.state)
  const scene = JSON.parse(frame.scene(state, doc)) as Scene
  const [top, right, bottom, left] = JSON.parse(frame.page(doc)).insets as number[]
  const parts = JSON.parse(frame.normalise(state, doc)).parts || []
  frame.free()
  flushSync(() => root.render(
    <div key={++n} id="frame-test" style={{ position: 'fixed', inset: 0 }}>
      <main id="main" style={{ position: 'absolute', top, right, bottom, left }} />
      <FrameView scene={scene} rightToLeft={!!frameCase.rightToLeft} parts={parts} onPick={() => {}} hrefOf={(s) => hrefFor(s.action as Action | undefined)} />
    </div>,
  ))
  await document.fonts.ready
  await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))
  return readFrame(document.getElementById('frame-test')!, document.getElementById('main')!)
}

// The app's own frame hook (sdui/frame/useFrame.ts) with a menu: the production build of the frame, the theme the
// page is drawn in, the letters it measures with, and choosing an entry. For --probe checks; no golden layout.
function AppFrameProbe({ menu, picks }: { menu: Menu; picks: string[] }) {
  const f = useFrame(menu, undefined, { pathname: '/library/3', search: '' }, { name: 'Riverside Home', colouring: 'auto' })
  return <div id="frame-test" style={{ position: 'fixed', inset: 0 }}><main id="main" style={{ position: 'absolute', top: f.insets[0], right: f.insets[1], bottom: f.insets[2], left: f.insets[3] }} />
    {f.scene && <FrameView scene={f.scene} hrefOf={(s) => hrefFor(s.action as Action | undefined)} onPick={(i) => { const a = f.pick(i); picks.push(JSON.stringify(a)) }} />}</div>
}
async function sduiAppFrame(menu: Menu) {
  const picks: string[] = []
  flushSync(() => root.render(<AppFrameProbe key={++n} menu={menu} picks={picks} />))
  for (let i = 0; i < 100 && !document.querySelector('.sdui-frame-stop'); i++) await new Promise((r) => setTimeout(r, 50))
  const frame = readFrame(document.getElementById('frame-test')!, document.getElementById('main')!)
  const more = document.querySelector<HTMLElement>('[data-frame-part="more"]')
  more?.click()
  await new Promise((r) => setTimeout(r, 100))
  const after = readFrame(document.getElementById('frame-test')!, document.getElementById('main')!)
  ;(document.querySelector<HTMLElement>('[data-frame-node="lib-1"]'))?.click()
  return { frame, afterMore: after.entries?.filter((e) => e.group === 'nav.more').map((e) => e.label), picks }
}

// The corner (sdui/frame/corner.ts): a view says it plays there; the frame places it, offers Expand and Close, and
// Close stops it. For --probe checks.
async function sduiCorner(menu: Menu) {
  let stopped = 0
  setCorner({ label: 'Live TV', to: '/tv/watch/7', stop: () => { stopped++; setCorner(null) } })
  const shown = await sduiAppFrame(menu)
  for (let i = 0; i < 40 && !currentPlace(); i++) await new Promise((r) => setTimeout(r, 50))
  const place = currentPlace()
  const stops = Array.from(document.querySelectorAll<HTMLElement>('.sdui-frame-stop')).filter((e) => /corner/i.test(e.dataset.frameNode || ''))
  const names = stops.map((e) => e.dataset.frameNode + ':' + e.tagName.toLowerCase() + ':' + (e.getAttribute('aria-label') || ''))
  stops.find((e) => e.dataset.framePart === 'cornerClose')?.click()
  await new Promise((r) => setTimeout(r, 100))
  return { place, names, stopped, after: currentPlace(), picks: shown.picks }
}

// sduiAppCase: the case's page drawn twice with the device this window is. Once straight by the renderer, and once by
// the app: its route asks its wire, the fake server above answers renderScreen with the page, and its host draws it.
// The two must make the same markup (the golden pass shows the first is right). Ids React makes up are left out.
// The clock's own moment is left out too: the two passes draw it some milliseconds apart.
const markup = () => (document.querySelector('main')?.innerHTML || '').replace(/(«|:)r[0-9a-z]+(»|:)/g, '#').replace(/ datetime="[^"]*"/g, '')
async function settle(check: () => boolean) {
  for (let i = 0; i < 200 && !check(); i++) await new Promise((r) => setTimeout(r, 15))
  await document.fonts.ready
  await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))
  // A row near its end asks for more when it is seen, which is after layout: give both passes the same time for it.
  await new Promise((r) => setTimeout(r, 150))
  await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))
}
// The page drawn straight, asking for a section's further items as ScreenPage does: the section is busy from then on.
function DirectPage({ doc, device }: { doc: Document; device: Device }) {
  const [busy, setBusy] = useState<Set<string>>(() => new Set())
  const handlers = useMemo(() => ({
    act: () => {}, failed: () => false, menu: () => {}, setQuery: () => {},
    busy: (id: string) => busy.has(id),
    more: (id: string, url?: string) => {
      const node = findNode(doc.root, id)
      if (url || (node && moreOf(node)?.url)) setBusy((b) => (b.has(id) ? b : new Set(b).add(id)))
    },
  }), [busy, doc])
  return <PageView doc={doc} device={device} handlers={handlers} />
}

async function sduiAppCase(doc: Document) {
  const layout = buildPage(doc).layout
  localStorage.clear()
  setTvMode(layout.formFactor === 'tv')
  setCommandSpecs([...commandsIn(doc.root)].map((op) => ({ op, method: 'POST', path: '/api/v1/x' })))
  setWire(testWire)
  const device = currentDevice()
  const style = { padding: `0 ${sideMargin(layout)}px`, margin: 0, maxWidth: 'none' }
  flushSync(() => root.render(
    <MemoryRouter key={++n}><SduiHostProvider value={host}>
      <main className="content" id="main" style={style}><DirectPage doc={doc} device={device} /></main>
    </SduiHostProvider></MemoryRouter>,
  ))
  await settle(() => true)
  const direct = markup()
  appDoc = doc
  asked.length = 0
  flushSync(() => root.render(
    <MemoryRouter key={++n} initialEntries={['/']}>
      <SessionProvider waiting={() => <p id="waiting" />}>
        <AppSduiHost><main className="content" id="main" style={style}><ScreenRoute fallback={<p id="fallback" />} /></main></AppSduiHost>
      </SessionProvider>
    </MemoryRouter>,
  ))
  await settle(() => !!document.querySelector('main') && !document.querySelector('main .spinner, main #fallback') && asked.length > 0 && markup().length > 0)
  const app = markup()
  appDoc = null
  return { same: direct === app, direct, app, asked: asked.map((a) => ({ path: a.path, width: a.body.width, height: a.body.height })) }
}

// sduiAppMenu: a menu with this shell drawn twice. Once straight, by useFrame and FrameView, and once by the app's
// ServerFrame, which asks its wire for the menu (renderMenu, the fake server above). The frames must be the same.
const menuOf = (shell: Shell, formFactor: string): Menu => ({
  version: 9, formFactor, overflow: 'more', shell,
  items: [
    { id: 'home', label: 'Home', icon: 'home', kind: 'page', route: '/', placement: 'primary', page: 'home' },
    { id: 'lib-1', label: 'Films', icon: 'movie', kind: 'page', route: '/library/1', placement: 'primary', page: 'library', params: { library: '1' } },
    { id: 'settings', label: 'Settings', icon: 'settings', kind: 'native', route: '/settings', placement: 'end', screen: 'settings' },
  ],
} as Menu)
const BRAND = { name: 'Test', colouring: 'auto', parts: NAME_PARTS, mark: 'T' }
function DirectFrame({ menu }: { menu: Menu }) {
  const f = useFrame(menu, undefined, { pathname: '/', search: '' }, BRAND)
  return <div className="app app-framed">{f.scene && <FrameView scene={f.scene} rightToLeft={f.rightToLeft} hrefOf={(s) => hrefFor(s.action as Action | undefined)} onPick={() => {}} />}</div>
}
// The status bar's clock is read when each frame is drawn, and the two drawings can fall either side of a minute:
// the time it says is left out of the comparison (where it stands and how it is styled still count).
const frameMarkup = () => (document.querySelector('.sdui-frame')?.outerHTML || '').replace(/(«|:)r[0-9a-z]+(»|:)/g, '#').replace(/>\d{1,2}:\d{2}(?:\s?[AP]M)?</g, '>#:##<')
async function sduiAppMenu(shell: Shell, formFactor: string) {
  ready ||= Promise.all([golden.default(), lettersReady()])
  await ready
  localStorage.clear()
  setTvMode(formFactor === 'tv')
  setWire(testWire)
  // What Frame said when it couldn't lay the menu out (useFrame warns), to show why a frame is missing.
  const said: string[] = []
  const warn = console.warn
  console.warn = (...a: unknown[]) => { said.push(a.map(String).join(' ').slice(0, 300)); warn(...a) }
  const menu = menuOf(shell, formFactor)
  flushSync(() => root.render(<MemoryRouter key={++n}><DirectFrame menu={menu} /></MemoryRouter>))
  await settle(() => !!document.querySelector('.sdui-frame-stop'))
  const direct = frameMarkup()
  appMenu = menu
  asked.length = 0
  flushSync(() => root.render(
    <MemoryRouter key={++n} initialEntries={['/']}>
      <SessionProvider waiting={() => <p id="waiting" />}><ServerFrame><p /></ServerFrame></SessionProvider>
    </MemoryRouter>,
  ))
  await settle(() => !!document.querySelector('.sdui-frame-stop'))
  const app = frameMarkup()
  appMenu = null
  console.warn = warn
  return { same: !!direct && direct === app, direct, app, asked: asked.map((a) => a.path), said }
}

// A second of silence as a WAV file, made here: the player is tried with no real media, and never makes a sound
// (every media element is muted before it plays).
function silence(): string {
  const rate = 8000, n = rate, b = new DataView(new ArrayBuffer(44 + n))
  const put = (at: number, s: string) => [...s].forEach((c, i) => b.setUint8(at + i, c.charCodeAt(0)))
  put(0, 'RIFF'); b.setUint32(4, 36 + n, true); put(8, 'WAVE'); put(12, 'fmt '); b.setUint32(16, 16, true); b.setUint16(20, 1, true)
  b.setUint16(22, 1, true); b.setUint32(24, rate, true); b.setUint32(28, rate, true); b.setUint16(32, 1, true); b.setUint16(34, 8, true)
  put(36, 'data'); b.setUint32(40, n, true)
  for (let i = 0; i < n; i++) b.setUint8(44 + i, 128)
  return URL.createObjectURL(new Blob([b], { type: 'audio/wav' }))
}
const play = HTMLMediaElement.prototype.play
HTMLMediaElement.prototype.play = function (this: HTMLMediaElement) { this.muted = true; this.volume = 0; return play.call(this) }

// sduiPlay: a play action's page, /play/:item, through the app's player and the playback routes of a fake server.
// It plays (muted silence), changes the sound track (asked for again where it got to, the first stopped), goes back
// to the page (the bar in the corner) and stops (the second stopped, the place kept). Answers what went wrong.
async function sduiPlay() {
  const wav = silence()
  const calls: { method: string; path: string; body?: Record<string, unknown> }[] = []
  let made = 0
  const track = (index: number, language: string) => ({ index, codec: 'aac', language, default: index === 0, forced: false })
  playing = (path, method, body, json) => {
    calls.push({ method, path, body: body as Record<string, unknown> })
    if (method === 'GET' && path === '/api/v2/items/42') return json({ id: '42', libraryId: '1', kind: 'movie', title: 'Test film', addedAt: '2026-01-01T00:00:00Z', runtimeMs: 1000 })
    if (method === 'POST' && path === '/api/v2/items/42/playback') {
      const b = body as { audioTrack?: number; positionMs?: number }
      return json({ id: 'p' + ++made, method: 'direct', reasons: [], url: wav, mimeType: 'audio/wav', positionMs: b.positionMs ?? 0, runtimeMs: 1000,
        audioTrack: b.audioTrack ?? 0, audioTracks: [track(0, 'en'), track(1, 'fr')], subtitleTracks: [] })
    }
    if (method === 'DELETE' || method === 'PUT') return new Response(null, { status: 204 })
    return json({ type: 'about:blank', title: 'Not found', status: 404 }, 404)
  }
  const wrong: string[] = []
  const press = (sel: string, text?: string) => {
    const el = [...document.querySelectorAll<HTMLElement>(sel)].find((e) => !text || e.textContent?.trim() === text || e.getAttribute('aria-label') === text)
    if (!el) { wrong.push(`nothing to press: ${sel} ${text || ''}`); return false }
    el.click(); return true
  }
  const until = async (what: string, check: () => boolean) => { for (let i = 0; i < 200 && !check(); i++) await new Promise((r) => setTimeout(r, 15)); if (!check()) wrong.push(what) }
  const posts = () => calls.filter((c) => c.method === 'POST')
  flushSync(() => root.render(
    <MemoryRouter key={++n} initialEntries={['/play/42']}>
      <SessionProvider waiting={() => <p id="waiting" />}>
        <PlayerHost><Routes><Route path="/" element={<p id="home" />} /><Route path="play/:item" element={<PlayRoute />} /></Routes></PlayerHost>
      </SessionProvider>
    </MemoryRouter>,
  ))
  await until('the player never asked to play', () => posts().length === 1 && !!document.querySelector('.ap-full .ap-play'))
  const first = posts()[0]?.body as { device?: { hls?: unknown; video?: unknown[] }; positionMs?: number } | undefined
  if (first && (typeof first.device?.hls !== 'boolean' || !Array.isArray(first.device?.video))) wrong.push(`the request to play had no device: ${JSON.stringify(first)}`)
  if (first && 'positionMs' in first) wrong.push('the request to play gave a place, where resume leaves it to the server')
  if (!document.querySelector('.ap-full h1')?.textContent?.includes('Test film')) wrong.push('the title is not shown')
  const media = document.querySelector<HTMLMediaElement>('.ap-video')
  if (media && !media.muted && !media.paused) wrong.push('the player made a sound')
  if (!document.querySelector('.ap-seek[aria-valuetext]')) wrong.push('the seek bar says nothing to a screen reader')
  // The sound track: from the settings panel, asked for again where it got to; the first playback stopped.
  press('.ap-top .ap-pill', 'Audio, subtitles and speed')
  await until('the settings panel did not open', () => !!document.querySelector('.ap-sheet[role="dialog"] [role="menuitemradio"]'))
  const tabs = [...document.querySelectorAll('.ap-tab')].map((e) => e.textContent)
  if (tabs.join() !== 'Audio,Subtitles,Speed') wrong.push(`the panel's tabs are ${tabs.join()}`)
  // The second sound track, whatever this browser's language calls it.
  const second = document.querySelectorAll<HTMLElement>('.ap-sheet .ap-choice')[1]
  if (second) second.click(); else wrong.push('the panel lists one sound track, not two')
  await until('choosing a sound track did not ask again', () => posts().length === 2)
  const again = posts()[1]?.body as { audioTrack?: number; positionMs?: unknown } | undefined
  if (again && (again.audioTrack !== 1 || typeof again.positionMs !== 'number')) wrong.push(`the sound track was asked for as ${JSON.stringify(again)}`)
  await until('the first playback was not stopped', () => calls.some((c) => c.method === 'DELETE' && c.path === '/api/v2/playbacks/p1'))
  document.querySelector<HTMLElement>('.ap-sheet')?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
  await until('Escape did not put the panel away', () => !document.querySelector('.ap-sheet'))
  // Back to the page: the same player, as the bar in the corner.
  // A remote's Back on the picture, as tv.ts leaves it to the player.
  const picture = document.querySelector<HTMLElement>('.ap-full')
  // The panel gives the focus back to what opened it: the player keeps it, so a remote still has something to press.
  await until('closing the panel left the focus outside the player, so a remote has nothing to press', () => !!picture && picture.contains(document.activeElement))
  picture?.focus()
  picture?.dispatchEvent(new KeyboardEvent('keydown', { key: 'GoBack', bubbles: true, cancelable: true }))
  await until('Back did not keep it playing in the corner', () => !!document.querySelector('#home') && !!document.querySelector('.ap-docked .ap-bar'))
  if (posts().length !== 2) wrong.push('going back asked to play again: the player was drawn anew')
  press('.ap-bar .ap-pill', 'Stop')
  await until('Stop did not stop the playback', () => calls.some((c) => c.method === 'DELETE' && c.path === '/api/v2/playbacks/p2'))
  await until('Stop did not keep the place', () => calls.some((c) => c.method === 'PUT' && c.path === '/api/v2/items/42/progress'))
  if (document.querySelector('.ap')) wrong.push('the player is still there after Stop')
  playing = null
  URL.revokeObjectURL(wav)
  return { wrong, calls: calls.map((c) => `${c.method} ${c.path}`) }
}

// sduiQueue: music from this session's queue, through the app's player and the queue routes of a fake server. It
// shows the queue's entry (its second line, as music), lists what plays next, and Next asks the server to advance from
// the current entry at the version shown, then plays what it answered in the same player, the first playback stopped.
async function sduiQueue() {
  const wav = silence()
  const calls: { method: string; path: string; url: string; body?: Record<string, unknown> }[] = []
  const entry = (n: number, title: string) => ({ entryId: 'e' + n, itemId: String(49 + n), title, subtitle: 'Test band', kind: 'track', hasVideo: false, runtimeMs: 1000, played: false })
  const items = [entry(1, 'Song A'), entry(2, 'Song B'), entry(3, 'Song C')]
  const queue = (version: number, current: string) => ({ version, items, current, shuffle: false, repeat: 'off' })
  const playback = (id: string) => ({ id, method: 'direct', reasons: [], url: wav, mimeType: 'audio/wav', positionMs: 0, runtimeMs: 1000, kind: 'music', hasVideo: false, audioTracks: [], subtitleTracks: [] })
  playing = (path, method, body, json, url) => {
    calls.push({ method, path, url, body: body as Record<string, unknown> })
    const song = /^\/api\/v2\/items\/(5[012])$/.exec(path)
    if (method === 'GET' && song) return json({ id: song[1], libraryId: '2', kind: 'track', title: items[Number(song[1]) - 50].title, addedAt: '2026-01-01T00:00:00Z', runtimeMs: 1000 })
    if (method === 'GET' && path === '/api/v2/queue') return json(queue(1, 'e1'))
    if (method === 'POST' && path === '/api/v2/items/50/playback') return json(playback('q1'))
    if (method === 'POST' && path === '/api/v2/queue/advance') return json({ queue: queue(2, 'e2'), playback: playback('q2') })
    if (method === 'DELETE' || method === 'PUT') return new Response(null, { status: 204 })
    return json({ type: 'about:blank', title: 'Not found', status: 404 }, 404)
  }
  const wrong: string[] = []
  const until = async (what: string, check: () => boolean) => { for (let i = 0; i < 200 && !check(); i++) await new Promise((r) => setTimeout(r, 15)); if (!check()) wrong.push(what) }
  const pill = (text: string) => [...document.querySelectorAll<HTMLElement>('.ap-full .ap-pill')].find((e) => e.textContent?.trim() === text)
  flushSync(() => root.render(
    <MemoryRouter key={++n} initialEntries={['/play/50']}>
      <SessionProvider waiting={() => <p id="waiting" />}>
        <PlayerHost><Routes><Route path="/" element={<p id="home" />} /><Route path="play/:item" element={<PlayRoute />} /></Routes></PlayerHost>
      </SessionProvider>
    </MemoryRouter>,
  ))
  await until('the player never showed the queue (no Up next)', () => !!pill('Up next') && !!pill('Next'))
  if (!document.querySelector('.ap-full.ap-sound')) wrong.push('sound alone (hasVideo false) is not drawn as music')
  if (!document.querySelector('.ap-title')?.textContent?.includes('Test band')) wrong.push('the entry\'s second line is not shown')
  pill('Up next')?.click()
  await until('Up next did not list the queue', () => document.querySelectorAll('.ap-queue-row').length === 3)
  const names = [...document.querySelectorAll('.ap-queue-row .ap-queue-play')].map((b) => b.getAttribute('aria-label'))
  if (names.join(' | ') !== 'Now playing: Song A, Test band | Play Song B, Test band | Play Song C, Test band') wrong.push(`the queue reads as ${names.join(' | ')}`)
  if (document.querySelector('.ap-queue-row.now button[aria-label^="Move"]')) wrong.push('the entry playing can be moved')
  if (!document.querySelector('.ap-queue-row button[aria-label="Move Song C, Test band down"]:disabled')) wrong.push('the last row can be moved down')
  if (!document.querySelector('.ap-queue-modes [role="switch"][aria-checked="false"]')) wrong.push('Shuffle is not a switch, off')
  if (![...document.querySelectorAll('.ap-queue-modes button')].some((b) => b.textContent === 'Repeat: off')) wrong.push('Repeat does not say it is off')
  document.querySelector<HTMLElement>('.ap-sheet')?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
  await until('the panel did not close', () => !document.querySelector('.ap-sheet'))
  pill('Next')?.click()
  await until('Next did not ask the server to advance', () => calls.some((c) => c.path === '/api/v2/queue/advance'))
  const advance = calls.find((c) => c.path === '/api/v2/queue/advance')
  if (advance && (advance.body?.direction !== 'next' || advance.body?.from !== 'e1' || !advance.body?.device || !advance.url.includes('version=1'))) wrong.push(`advance was asked as ${advance.url} ${JSON.stringify(advance.body)}`)
  await until('the next song did not play in the same player', () => !!document.querySelector('.ap-title')?.textContent?.includes('Song B'))
  await until('the first playback was not stopped', () => calls.some((c) => c.method === 'DELETE' && c.path === '/api/v2/playbacks/q1'))
  if (calls.some((c) => c.method === 'POST' && c.path === '/api/v2/items/51/playback')) wrong.push('the next song was asked for again, past the playback advance gave')
  pill('Up next')?.click()
  await until('after Next, the song played is not shown above, dimmed', () => !!document.querySelector('.ap-queue-row.played') && !!document.querySelector('.ap-queue-row.now .ap-queue-play[aria-label^="Now playing: Song B"]'))
  playing = null
  flushSync(() => root.render(<p />))
  URL.revokeObjectURL(wav)
  return { wrong, calls: calls.map((c) => `${c.method} ${c.url}`) }
}

Object.assign(window, { sduiQueue, sduiPlay, sduiCase, sduiAppCase, sduiAppMenu, sduiFrame, sduiAppFrame, sduiCorner })
