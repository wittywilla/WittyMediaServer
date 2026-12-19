// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// web/tests/screens: proves the browser draws SDUI 9 as the other apps do. Every golden case of the SDK is drawn by the
// app's own page in a real browser, the layout is read off the page, and `witty screens test --layouts` says whether
// it is right. No server, no sound.
//
//   WITTY_MODULE=<a WittyModule checkout> node scripts/test-screens.mjs [--only <text in a case's id>] [--keep <folder>] [--shots] [--debug]
//
// --keep writes the layouts (and with --shots, a picture of each case) to a folder; --debug leaves the code readable.
//
// WITTY=<path> is the witty program to use; without it, the checkout's is built and run with cargo.
import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { dirname, extname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { build } from 'vite'
import react from '@vitejs/plugin-react'
import { launch } from './cdp.mjs'
import { pin } from './sdui-sdk.mjs'

const web = join(dirname(fileURLToPath(import.meta.url)), '..')
const args = process.argv.slice(2)
const option = (name) => { const i = args.indexOf(name); return i < 0 ? '' : args[i + 1] }
const sdk = process.env.WITTY_MODULE || ''
if (!sdk) { console.error(`Set WITTY_MODULE to a checkout of ${pin.repository} at ${pin.commit}.`); process.exit(2) }
const head = spawnSync('git', ['-C', sdk, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).stdout.trim()
if (head !== pin.commit) { console.error(`${sdk} is at ${head.slice(0, 9)}, and web/sdui-sdk.json names ${pin.commit.slice(0, 9)}.`); process.exit(2) }

const work = mkdtempSync(join(tmpdir(), 'test-screens-'))
const out = option('--keep') || join(work, 'layouts')
mkdirSync(out, { recursive: true })
// The frame's test build, made from the pinned WittyModule (scripts/frame-wasm.mjs --golden).
const goldenPkg = join(work, 'frame-golden')
const made = spawnSync(process.execPath, [join(web, 'scripts/frame-wasm.mjs'), '--golden', goldenPkg], { stdio: 'inherit' })
if (made.status !== 0) { console.error('The frame\'s test build failed.'); process.exit(1) }
await build({
  root: join(web, 'tests/screens'), configFile: false, logLevel: 'error', publicDir: join(web, 'public'), base: './',
  plugins: [react()], define: { __SERVER_SCREENS__: 'true' }, resolve: { alias: { 'frame-golden': goldenPkg } }, build: { outDir: join(work, 'site'), emptyOutDir: true, minify: !args.includes('--debug') },
})

// A picture for every picture a page asks for.
const PIXEL = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==', 'base64')
const KINDS = { '.wasm': 'application/wasm', '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.woff2': 'font/woff2', '.svg': 'image/svg+xml' }
const server = createServer((req, res) => {
  const path = decodeURIComponent(new URL(req.url, 'http://x').pathname)
  const file = join(work, 'site', path === '/' ? 'index.html' : path)
  if (!path.includes('..') && existsSync(file)) { res.writeHead(200, { 'Content-Type': KINDS[extname(file)] || 'application/octet-stream' }); res.end(readFileSync(file)); return }
  // No server behind the page: its own requests find nothing (pictures draw as one pixel).
  if (req.headers['sec-fetch-dest'] === 'empty') { res.writeHead(404, { 'Content-Type': 'application/json' }); res.end('{"error":"none"}'); return }
  res.writeHead(200, { 'Content-Type': 'image/png' }); res.end(PIXEL)
})
await new Promise((ok) => server.listen(0, '127.0.0.1', ok))

const WIDTHS = { compact: 390, medium: 720, expanded: 1024, large: 1440 }
const browser = await launch({ width: 1440, height: 900, args: ['--enable-blink-features=ComputedAccessibilityInfo', '--lang=en'] })
const page = await browser.open(`http://127.0.0.1:${server.address().port}/`)
await page.send('Emulation.setScrollbarsHidden', { hidden: true })
await page.until('window.sduiCase')
let failed = 0, drawn = 0, appDrawn = 0
const only = option('--only')
for (const name of readdirSync(join(sdk, pin.cases)).filter((f) => f.endsWith('.json')).sort()) {
  const { id, expected } = JSON.parse(readFileSync(join(sdk, pin.cases, name), 'utf8'))
  if (!expected.layout || (only && !id.includes(only))) continue
  const l = expected.document.layout
  const width = l?.canvas?.width || WIDTHS[l?.breakpoint] || 1440, height = l?.canvas?.height || (width < 600 ? 844 : 900)
  await page.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false })
  try {
    const layout = await page.eval(`window.sduiCase(${JSON.stringify(expected.document)})`)
    writeFileSync(join(out, id + '.json'), JSON.stringify(layout, null, 2) + '\n')
    if (option('--probe')) console.log(id, await page.eval(option('--probe')))
    if (args.includes('--html')) writeFileSync(join(out, id + '.html'), await page.eval('document.querySelector("main").outerHTML'))
    if (args.includes('--shots')) writeFileSync(join(out, id + '.png'), await page.shot())
    drawn++
  } catch (e) { failed++; console.error(`${id}: ${e.message.split('\n').slice(0, 4).join('\n  ')}`) }
  // The same page through the app: its route, its wire to /api/v2 (a fake server here) and its host.
  try {
    const app = await page.eval(`window.sduiAppCase(${JSON.stringify(expected.document)})`)
    const want = [{ path: '/api/v2/screens/home', width, height }]
    if (!app.same) { failed++; { let i = 0; while (i < app.direct.length && app.direct[i] === app.app[i]) i++; const at = Math.max(0, i - 120); console.error(`${id}: the app draws it differently from the renderer, from character ${i}:\n  renderer: …${app.direct.slice(at, i + 200)}\n  app:      …${app.app.slice(at, i + 200)}`) } }
    else if (JSON.stringify(app.asked) !== JSON.stringify(want)) { failed++; console.error(`${id}: the app asked ${JSON.stringify(app.asked)}, not ${JSON.stringify(want)}.`) }
    else appDrawn++
  } catch (e) { failed++; console.error(`${id} (app): ${e.message.split('\n').slice(0, 4).join('\n  ')}`) }
}
console.log(`The app drew ${appDrawn} cases the same as the renderer, through /api/v2.`)
// The app's frame: the server's menu, asked for through the app's wire and drawn by ServerFrame, the same as useFrame
// and FrameView draw it straight. One menu for each look and form factor the cases have.
const shells = new Map()
for (const name of readdirSync(join(sdk, pin.cases)).filter((f) => f.endsWith('.json')).sort()) {
  const l = JSON.parse(readFileSync(join(sdk, pin.cases, name), 'utf8')).expected?.document?.layout
  if (l?.shell && (!only || name.includes(only))) shells.set(`${l.shell.experience}/${l.formFactor}`, { shell: l.shell, formFactor: l.formFactor, width: l.canvas?.width || WIDTHS[l.breakpoint] || 1440, height: l.canvas?.height || 900 })
}
let menus = 0
for (const [key, m] of shells) {
  await page.send('Emulation.setDeviceMetricsOverride', { width: m.width, height: m.height, deviceScaleFactor: 1, mobile: false })
  try {
    const r = await page.eval(`window.sduiAppMenu(${JSON.stringify(m.shell)}, ${JSON.stringify(m.formFactor)})`)
    if (!r.same) { let i = 0; while (i < r.direct.length && r.direct[i] === r.app[i]) i++; failed++; console.error(`menu ${key}: the app's frame differs from the renderer's, from character ${i}${r.said.length ? ` (Frame said: ${r.said.slice(0, 2).join(' | ')})` : ''}:\n  renderer: …${r.direct.slice(Math.max(0, i - 120), i + 200)}\n  app:      …${r.app.slice(Math.max(0, i - 120), i + 200)}`) }
    else if (JSON.stringify(r.asked) !== JSON.stringify(['/api/v2/menu'])) { failed++; console.error(`menu ${key}: the app asked ${JSON.stringify(r.asked)}, not POST /api/v2/menu once.`) }
    else menus++
  } catch (e) { failed++; console.error(`menu ${key} (app): ${e.message.split('\n').slice(0, 4).join('\n  ')}`) }
}
console.log(`The app's frame drew ${menus} of ${shells.size} menus the same as the renderer, through /api/v2.`)
// The app's player, through the fake server's playback routes, with no real media and no sound.
try {
  const r = await page.eval('window.sduiPlay()')
  if (r.wrong.length) { failed++; console.error(`player: ${r.wrong.join('; ')}\n  asked: ${r.calls.join(', ')}`) }
  else console.log(`The app's player played, changed its sound track, docked and stopped, through /api/v2 (${r.calls.length} requests).`)
} catch (e) { failed++; console.error(`player: ${e.message.split('\n').slice(0, 4).join('\n  ')}`) }
try {
  const r = await page.eval('window.sduiQueue()')
  if (r.wrong.length) { failed++; console.error(`queue: ${r.wrong.join('; ')}\n  asked: ${r.calls.join(', ')}`) }
  else console.log(`The app's player played music from the session's queue and went on to its next entry, through /api/v2 (${r.calls.length} requests).`)
} catch (e) { failed++; console.error(`queue: ${e.message.split('\n').slice(0, 4).join('\n  ')}`) }
// The golden frames: each laid out by Frame's test build in the page, drawn by the app's frame painter and read back
// (tests/screens/frame.ts) as <id>.frame.json.
const frames = join(sdk, dirname(pin.cases), 'frames')
const known = existsSync(join(frames, '..', 'frames.json')) ? JSON.parse(readFileSync(join(frames, '..', 'frames.json'), 'utf8')) : {}
let framed = 0
for (const name of existsSync(frames) ? readdirSync(frames).filter((f) => f.endsWith('.json')).sort() : []) {
  const golden = JSON.parse(readFileSync(join(frames, name), 'utf8'))
  if (!known[golden.id] || (only && !golden.id.includes(only))) continue
  const pageCase = golden.page ? JSON.parse(readFileSync(join(sdk, pin.cases, golden.page + '.json'), 'utf8')) : null
  await page.send('Emulation.setDeviceMetricsOverride', { width: golden.width, height: golden.height, deviceScaleFactor: 1, mobile: false })
  try {
    const layout = await page.eval(`window.sduiFrame(${JSON.stringify(golden)}, ${JSON.stringify(pageCase)})`)
    writeFileSync(join(out, golden.id + '.frame.json'), JSON.stringify(layout, null, 2) + '\n')
    if (args.includes('--shots')) writeFileSync(join(out, golden.id + '.frame.png'), await page.shot())
    framed++
  } catch (e) { failed++; console.error(`frame ${golden.id}: ${e.message.split('\n').slice(0, 4).join('\n  ')}`) }
}
console.log(`Drew ${framed} golden frames in the browser.`)

const errors = page.logs.filter((l) => l.startsWith('exception') || l.startsWith('error'))
if (errors.length) console.error([...new Set(errors)].slice(0, 10).join('\n'))
page.close(); await browser.close(); server.close()
console.log(`Drew ${drawn} cases in the browser.`)

let code = failed || errors.length ? 1 : 0
if (!only) {
  const [witty, first] = process.env.WITTY ? [process.env.WITTY, []] : ['cargo', ['run', '--quiet', '--release', '--manifest-path', join(sdk, 'Cargo.toml'), '--bin', 'witty', '--']]
  const r = spawnSync(witty, [...first, 'screens', 'test', '--cases', join(sdk, dirname(pin.cases)), '--layouts', out], { stdio: 'inherit' })
  if (r.status !== 0) code = 1
}
rmSync(work, { recursive: true, force: true })
process.exit(code)
