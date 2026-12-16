// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Draws a golden case's document with the app's own page, components and styles. What was drawn is read by read.ts.
// window.sduiCase(document) is what scripts/test-screens.mjs calls for each case; it answers with the layout as read.
import { createRoot } from 'react-dom/client'
import { flushSync } from 'react-dom'
import { MemoryRouter } from 'react-router-dom'
// The app's styles, in the order main.tsx has them.
import '../../src/pages/setup/setup.css'
import '../../src/pages/pair.css'
import { PageView } from '../../src/sdui/SduiPage'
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
import { buildPage, sideMargin } from '../../src/sdui/model'
import type { Action, Document } from '../../src/sdui/screens'
import { AudioProvider } from '../../src/audio/player'
import { setCommandSpecs } from '../../src/sdui/routes'
import { readPage } from './read'
import FrameView from '../../src/sdui/frame/FrameView'
import type { Scene } from '../../src/sdui/frame/scene'
import { readFrame } from './frame'

// What a press did, for the reader: an action the page was asked to run.
const done: Action[] = []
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
  return fetched(input, init)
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
const root = createRoot(document.getElementById('root')!)
let n = 0

async function sduiCase(doc: Document) {
  const layout = buildPage(doc).layout
  const tv = layout.formFactor === 'tv'
  localStorage.clear()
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
      <AppContext.Provider value={app}><AudioProvider>
        <main className="content" id="main" style={{ padding: `0 ${sideMargin(layout)}px`, margin: 0, maxWidth: 'none' }}>
          <PageView doc={doc} device={deviceOf(doc)} handlers={handlers} />
        </main>
      </AudioProvider></AppContext.Provider>
    </MemoryRouter>,
  ))
  await document.fonts.ready
  await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))
  return readPage(doc, acted)
}

// A golden frame: the scene Frame painted, the page's window inside it and the frame's regions (Frame::page and
// Frame::parts), drawn with the app's own frame. scripts/test-screens.mjs calls it; it answers with the frame as read.
async function sduiFrame(scene: Scene, insets: number[], parts: { id: string; rect: number[] }[], rightToLeft: boolean) {
  localStorage.clear()
  setTvMode(false)
  const [top, right, bottom, left] = insets
  flushSync(() => root.render(
    <div key={++n} id="frame-test" style={{ position: 'fixed', inset: 0 }}>
      <main id="main" style={{ position: 'absolute', top, right, bottom, left }} />
      <FrameView scene={scene} rightToLeft={rightToLeft} parts={parts} onPick={() => {}} />
    </div>,
  ))
  await document.fonts.ready
  await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))
  return readFrame(document.getElementById('frame-test')!, document.getElementById('main')!)
}

Object.assign(window, { sduiCase, sduiFrame })
