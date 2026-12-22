// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Playing on other devices, in a real browser: two tabs hold the app's own players and remote, and what one asks the
// other does. The server is a small one made here, which speaks the remote control calls of the contract; the film and
// the disc are a test picture with silence. Headless and muted.
//
//   node scripts/test-remote.mjs [--shots <folder>]        (needs ffmpeg, and a Chromium browser)
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { dirname, extname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import react from '@vitejs/plugin-react'
import { build } from 'vite'
import { launch } from './cdp.mjs'

const web = join(dirname(fileURLToPath(import.meta.url)), '..')
const shots = process.argv.includes('--shots') ? process.argv[process.argv.indexOf('--shots') + 1] : ''
if (shots) mkdirSync(shots, { recursive: true })
const work = mkdtempSync(join(tmpdir(), 'test-remote-'))
process.once('exit', () => rmSync(work, { recursive: true, force: true }))

const site = join(work, 'site')
await build({ root: join(web, 'tests/remote'), configFile: false, logLevel: 'error', publicDir: false, base: '/', plugins: [react()], build: { outDir: site, emptyOutDir: true } })
const source = ['-f', 'lavfi', '-i', 'testsrc=size=160x90:rate=5:duration=300', '-f', 'lavfi', '-i', 'anullsrc=r=22050:cl=mono', '-shortest', '-c:v', 'libx264', '-preset', 'ultrafast', '-g', '20', '-pix_fmt', 'yuv420p', '-c:a', 'aac', '-b:a', '16k']
for (const out of [['-movflags', '+faststart', 'film.mp4'], ['-f', 'hls', '-hls_time', '4', '-hls_playlist_type', 'vod', 'disc.m3u8']]) {
  const made = spawnSync('ffmpeg', ['-v', 'error', ...source, ...out], { cwd: work, encoding: 'utf8' })
  if (made.status !== 0) { console.error('ffmpeg: ' + (made.error?.message || made.stderr)); process.exit(2) }
}

// ---------------------------------------------------------------- the server

const TITLES = { 1: 'First film', 2: 'Second film', 9: 'A disc' }
const devices = new Map(), channels = new Map(), watchers = new Set(), waiting = new Map()
let count = 0
const sse = (res, event, data) => res.write(`event: ${event}\ndata: ${JSON.stringify(data)}\n\n`)
const seen = (d) => ({ ...d, online: channels.has(d.id), title: TITLES[d.state.itemId] })
const tell = (d) => { for (const w of watchers) sse(w, 'device', { device: seen(d) }) }
const command = (id, c) => new Promise((ok) => {
  const line = channels.get(id)
  if (!line) { ok({ ok: false, error: 'It can’t be reached.' }); return }
  const cid = 'c' + ++count
  waiting.set(cid, ok)
  sse(line, 'command', { ...c, id: cid })
  setTimeout(() => ok({ ok: false, error: 'It didn’t answer.' }), 9000)
})
const track = (index, language) => ({ index, codec: 'aac', language, default: index === 1, forced: false })
const film = (from) => ({ sessionId: 's1', info: { kind: 'dvd', label: 'A disc', mainTitle: 1, hasMenus: true, titles: [{ n: 1, durationSec: 300, chapters: 3, main: true }] }, stream: { url: '/media/disc.m3u8', token: 'film' },
  presentation: { kind: 'title', serial: ++count, media: { type: 'clip', startAt: from }, title: { ttn: 1, durationSec: 300, startSec: from, chapters: [0, 100, 200], audio: [{ n: 0, language: 'en' }, { n: 1, language: 'fr' }], subtitles: [{ n: 0, language: 'en' }], audioStream: disc.audio, subtitleStream: disc.subtitle, forcedStream: -1, frameW: 720, frameH: 480 } } })
const discMenu = () => ({ sessionId: 's1', info: { kind: 'dvd', label: 'A disc', mainTitle: 1, hasMenus: true }, presentation: { kind: 'menu', serial: ++count, media: { type: 'none', stillSec: -1 }, menu: { width: 720, height: 480, art: 1, buttons: [{ n: 1, x1: 10, y1: 10, x2: 200, y2: 60, up: 1, down: 2, left: 1, right: 1 }, { n: 2, x1: 10, y1: 80, x2: 200, y2: 130, up: 1, down: 2, left: 2, right: 2 }], selected: 1 } } })
const disc = { audio: 0, subtitle: -1, asked: [] }

const api = async (method, path, body, req, res) => {
  const say = (value, status = 200) => { res.writeHead(status, { 'Content-Type': 'application/json' }); res.end(value === undefined ? '' : JSON.stringify(value)) }
  const stream = () => { res.writeHead(200, { 'Content-Type': 'text/event-stream' }); res.write(':\n\n') }
  const at = (re) => re.exec(path)
  let m
  if (path === '/server') return say({ name: 'Test', version: '0', setUp: true })
  if (path === '/me') return say({ id: '1', name: 'Ada', role: 'admin', features: {} })
  if (path === '/events') { stream(); return undefined }
  if (path === '/remote-control') return say({ enabled: true, canControl: true })
  if (path === '/remote-control/events') {
    stream(); watchers.add(res); res.on('close', () => watchers.delete(res))
    return sse(res, 'snapshot', { devices: [...devices.values()].map(seen), serverTimeMs: Date.now() })
  }
  if (path === '/remote-control/devices' && method === 'POST') {
    const id = body.deviceId || 'dev' + ++count
    devices.set(id, { id, name: 'Browser ' + id, kind: body.kind, userId: '1', userName: 'Ada', mine: true, capabilities: body.capabilities, state: { status: 'idle' }, stateAt: Date.now() })
    return say({ v: 1, deviceId: id, capabilities: body.capabilities, heartbeatSec: 25 })
  }
  if ((m = at(/^\/remote-control\/devices\/(\w+)\/channel$/))) {
    stream(); channels.set(m[1], res); sse(res, 'hello', { v: 1, deviceId: m[1] }); tell(devices.get(m[1]))
    res.on('close', () => { if (channels.get(m[1]) === res) { channels.delete(m[1]); if (devices.has(m[1])) tell(devices.get(m[1])) } })
    return undefined
  }
  if ((m = at(/^\/remote-control\/devices\/(\w+)\/state$/))) { const d = devices.get(m[1]); if (!d) return say({ code: 'not_found' }, 404); d.state = body; d.stateAt = Date.now(); tell(d); return say({ serverTimeMs: Date.now() }) }
  if ((m = at(/^\/remote-control\/devices\/(\w+)\/ack$/))) { waiting.get(body.id)?.(body); res.writeHead(204); return res.end() }
  if ((m = at(/^\/remote-control\/devices\/(\w+)\/commands$/))) {
    let c = body, done = {}
    const from = c.type === 'cast' ? devices.get(c.from) : null
    if (from) c = { type: 'play', itemId: from.state.itemId, positionSec: from.state.positionSec, audio: from.state.audio, subtitle: from.state.subtitle, ...(from.state.queue ? { queue: from.state.queue, queueIndex: from.state.queueIndex } : {}) }
    const answer = await command(m[1], c)
    if (!answer.ok) return say({ code: 'device_refused', title: answer.error }, 409)
    if (from) done = { sourceStopped: (await command(from.id, { type: 'stop' })).ok }
    return say(done)
  }
  if ((m = at(/^\/remote-control\/devices\/(\w+)$/))) { devices.delete(m[1]); for (const w of watchers) sse(w, 'gone', { id: m[1] }); res.writeHead(204); return res.end() }
  if ((m = at(/^\/items\/(\w+)$/))) return say({ id: m[1], title: TITLES[m[1]], kind: 'movie' })
  if ((m = at(/^\/items\/(\w+)\/playback$/)) && method === 'POST') {
    return say({ id: m[1] === '9' ? '' : 'p' + ++count, method: 'direct', reasons: [], ...(m[1] === '9' ? { url: '', route: '/play/disc/discs/9' } : { url: '/media/film.mp4' }), mimeType: 'video/mp4', positionMs: body.positionMs ?? 0, runtimeMs: 300000, audioTrack: body.audioTrack ?? 1, audioTracks: [track(1, 'en'), track(2, 'fr')], subtitleTracks: [] })
  }
  if (path === '/modules/discs/discs/9/sessions') return say(discMenu())
  if (path.startsWith('/modules/discs/sessions/s1/action')) {
    disc.asked.push(body)
    if (body.type === 'title') return say(film(0))
    if (body.type === 'audio') { disc.audio = body.stream; const a = film(body.positionSec); a.stream.token = 'film' + body.stream; return say(a) }
    if (body.type === 'subtitle') { disc.subtitle = body.on ? body.stream : -1; return say(film(0)) }
    return say(discMenu())
  }
  if (method === 'PUT' || method === 'DELETE' || method === 'POST') { res.writeHead(204); return res.end() }
  return say({ code: 'not_found', title: 'Nothing here' }, 404)
}
const KINDS = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.mp4': 'video/mp4', '.m3u8': 'application/vnd.apple.mpegurl', '.ts': 'video/mp2t' }
const server = createServer(async (req, res) => {
  const { pathname } = new URL(req.url, 'http://x')
  if (pathname.startsWith('/api/v2')) {
    let text = ''
    for await (const part of req) text += part
    await api(req.method, pathname.slice(7), text ? JSON.parse(text) : {}, req, res)
    return
  }
  const file = pathname.startsWith('/media/') ? join(work, pathname.slice(7)) : [join(site, pathname), join(site, 'index.html')].find((f) => extname(f) && existsSync(f))
  if (pathname.includes('..') || !file || !existsSync(file)) { res.writeHead(404); res.end(); return }
  const all = readFileSync(file)
  const range = /bytes=(\d+)-(\d*)/.exec(req.headers.range || '')
  const from = range ? Number(range[1]) : 0, to = range?.[2] ? Number(range[2]) : all.length - 1
  res.writeHead(range ? 206 : 200, { 'Content-Type': KINDS[extname(file)] || 'application/octet-stream', 'Accept-Ranges': 'bytes', 'Content-Length': to - from + 1, ...(range ? { 'Content-Range': `bytes ${from}-${to}/${all.length}` } : {}) })
  res.end(all.subarray(from, to + 1))
})
await new Promise((ok) => server.listen(0, '127.0.0.1', ok))
const base = `http://127.0.0.1:${server.address().port}`

// ---------------------------------------------------------------- two tabs

const browser = await launch({ width: 1100, height: 800, args: ['--lang=en'] })
// Each by its own name for this computer: a browser has six connections to one address for all its tabs together, and two
// devices don't share them.
const other = base.replace('127.0.0.1', 'localhost')
const [hand, screen] = [await browser.open(base + '/remote'), await browser.open(other + '/')]
// Both are looked at, as two screens would be: a tab in the background holds no channel.
for (const tab of [hand, screen]) await tab.send('Emulation.setFocusEmulationEnabled', { enabled: true })
const NAMED = (words) => `[...document.querySelectorAll('button, input, select')].filter((e) => e.getClientRects().length).find((e) => (e.getAttribute('aria-label') || e.closest('label, .ui-field')?.querySelector('label, .ui-field-label')?.textContent || e.textContent).trim().startsWith(${JSON.stringify(words)}))`
const press = async (tab, words) => { await tab.until(NAMED(words), 8000, 'the button ' + words); await tab.eval(`${NAMED(words)}.click()`) }
const video = "document.querySelector('.player-host video')"
let shot = 0
const picture = async (tab, name) => { if (shots) writeFileSync(join(shots, `${++shot}-${name}.png`), await tab.shot()) }
let failed = 0
const check = async (name, run) => {
  try { await run(); console.log('ok   ' + name) } catch (e) {
    failed++
    console.log('FAIL ' + name + '\n     ' + e.message)
    for (const [who, tab] of [['hand', hand], ['screen', screen]]) { console.log(`     ${who}: ${(await tab.eval('location.pathname + " " + document.body.innerText')).replace(/\s+/g, ' ').slice(0, 400)}`); console.log('     ' + tab.logs.slice(-4).join('\n     ')); await picture(tab, 'failed-' + who) }
  }
}
const deviceOf = (tab) => tab.eval("sessionStorage.getItem('witty.remote.device')")
let there = ''

await check('each tab is a device, and sees the other and not itself', async () => {
  await screen.until("sessionStorage.getItem('witty.remote.device')")
  there = await deviceOf(screen)
  await hand.until(`document.querySelectorAll('.ro-device').length === 1 && document.body.innerText.includes('Browser ${there}')`)
  await press(hand, 'Remote')
})
await check('home and the arrow keys work on it', async () => {
  await press(hand, 'Down')
  await screen.until("document.activeElement?.tagName === 'A'")
  await press(hand, 'Select')
  await screen.until("location.pathname === '/remote'")
  await press(hand, 'Home')
  await screen.until("location.pathname === '/'")
})
await check('a queue started there plays, seeks, changes sound and steps on', async () => {
  const r = await fetch(`${base}/api/v2/remote-control/devices/${there}/commands`, { method: 'POST', body: JSON.stringify({ type: 'play', queue: ['1', '2'], positionSec: 40, audio: '2' }) })
  assert.equal(r.status, 200, await r.text())
  await screen.until(`${video}?.currentTime > 39 && !${video}.paused`)
  await hand.until("document.body.innerText.includes('Playing First film')")
  await press(hand, 'Forward 30')
  await screen.until(`${video}.currentTime > 69`)
  await hand.until(`${NAMED('Audio')}?.value === '2'`)
  await picture(hand, 'remote')
  await press(hand, 'Mute')
  await screen.until(`${video}.muted`)
  await press(hand, 'Pause')
  await screen.until(`${video}.paused`)
  await hand.until("document.body.innerText.includes('Paused: First film')")
  await press(hand, 'Next')
  await screen.until("location.pathname === '/play/2'")
  await hand.until("document.body.innerText.includes('Playing Second film') && document.body.innerText.includes('2 of 2')")
})
await check('the last of a queue says so', async () => {
  await press(hand, 'Next')
  await hand.until("document.querySelector('.ro-device [role=alert]')?.textContent.includes('last one')")
})
await check('it moves here, with its place and its queue, and stops there', async () => {
  await screen.eval(`${video}.currentTime = 120`)
  await hand.until("Number(document.querySelector('.ro-range').value) >= 119")
  await press(hand, 'Move here')
  await hand.until(`location.pathname === '/play/2' && ${video}?.currentTime > 119`)
  await screen.until("!document.querySelector('.player-host')")
})
await check('a player hands over to another device, and stops here once it plays there', async () => {
  await hand.eval("document.querySelector('.ap').dispatchEvent(new PointerEvent('pointermove', { bubbles: true, pointerType: 'mouse' }))")
  await press(hand, 'Play on another device')
  await press(hand, 'Play there')
  await screen.until(`location.pathname === '/play/2' && ${video}?.currentTime > 119`)
  await hand.until("!document.querySelector('.player-host')")
})
await check('a disc is moved into its film: past the menu, at its place, with its tracks', async () => {
  await press(await (async () => { await hand.go(base + '/remote'); return hand })(), 'Remote')
  const r = await fetch(`${base}/api/v2/remote-control/devices/${there}/commands`, { method: 'POST', body: JSON.stringify({ type: 'play', itemId: '9', positionSec: 150, audio: '1', subtitle: 'off' }) })
  assert.equal(r.status, 200, await r.text())
  await screen.until(`location.pathname === '/play/disc/discs/9' && ${video}?.currentTime > 149 && !${video}.paused`)
  assert.deepEqual(disc.asked.filter((a) => a.type === 'title' || a.type === 'audio').map((a) => [a.type, a.ttn ?? a.stream]), [['title', 1], ['audio', 1]])
  await hand.until("document.body.innerText.includes('Playing A disc')")
  await picture(screen, 'disc')
})
await check('a disc is steered: chapters, pause, subtitles, stop', async () => {
  await press(hand, 'Next')
  await screen.until(`${video}.currentTime >= 200`)
  await press(hand, 'Pause')
  await screen.until(`${video}.paused`)
  await hand.until(NAMED('Subtitles'))
  await hand.eval(`(() => { const s = ${NAMED('Subtitles')}; Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set.call(s, '0'); s.dispatchEvent(new Event('change', { bubbles: true })) })()`)
  await screen.until('true')
  for (let i = 0; i < 50 && disc.subtitle !== 0; i++) await new Promise((r) => setTimeout(r, 100))
  assert.equal(disc.subtitle, 0)
  await press(hand, 'Stop')
  await screen.until("!document.querySelector('.player-host')")
  await hand.until("document.body.innerText.includes('Nothing playing')")
})
await check('a browser that lets no one play on it leaves the lists', async () => {
  await screen.go(other + '/remote')
  await hand.until("document.querySelectorAll('.ro-device').length === 1")
  await screen.until("document.querySelector('.ro [role=checkbox], .ro [role=switch]')")
  await screen.eval("document.querySelector('.ro [role=checkbox], .ro [role=switch]').click()")
  await hand.until("document.querySelectorAll('.ro-device').length === 0")
  await picture(hand, 'none')
})
for (const tab of [hand, screen]) { const bad = tab.logs.filter((l) => /^(error|exception)/.test(l)); if (bad.length) { failed++; console.log('FAIL errors on the page\n     ' + bad.join('\n     ')) } }
await browser.close()
server.close()
console.log(failed ? `${failed} failed` : 'all passed')
process.exit(failed ? 1 : 0)
