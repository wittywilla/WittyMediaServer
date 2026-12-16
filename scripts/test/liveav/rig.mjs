// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The live A/V suite's browser driver (README.md): a real browser (Chromium or Edge over the DevTools protocol, Firefox
// over WebDriver BiDi, with a window unless --headless) against a running server, following a plan of steps, with the
// meter (meter.js) in every page. It writes what was recorded, and prints the analysis (analyse.mjs) as JSON; the exit
// code is 1 when a step broke a rule.
//
//   node rig.mjs <chromium|edge|firefox> <out.json> [--plan step,step,...] [--secs N] [--ref clip.mp4] [--throttle]
//                [--phone] [--headless]          (WMS_URL and WMS_TOKEN: the server and a signed-in token)
//
// Steps (each held for --secs, or step@seconds): ref (the reference clip, first: the measuring path's own delay),
// <channel key> (a cold tune-in by its address), up / down (channel up and down: a warm change), pause:N (paused for N
// seconds, then played). --throttle puts a 5 Mbit/s, 50 ms link between the browser and the server; --phone is a
// phone's screen and touch. Browsers: LIVEAV_CHROMIUM / LIVEAV_FIREFOX, else where each usually is.
import { spawn } from 'node:child_process'
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from 'node:fs'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { join, dirname } from 'node:path'
import net from 'node:net'
import { fileURLToPath } from 'node:url'
import { analyse } from './analyse.mjs'

const here = dirname(fileURLToPath(import.meta.url))
const [browser, out, ...rest] = process.argv.slice(2)
if (!browser || !out || out.startsWith('--')) { console.error('usage: node rig.mjs <chromium|edge|firefox> <out.json> [options]'); process.exit(2) }
const opt = (k, d) => { const i = rest.indexOf('--' + k); return i < 0 ? d : (rest[i + 1] && !rest[i + 1].startsWith('--') ? rest[i + 1] : true) }
const THROTTLE = !!opt('throttle', false), PHONE = !!opt('phone', false), HEADLESS = !!opt('headless', false) || process.env.LIVEAV_HEADLESS === '1'
const SECS = Number(opt('secs', 40))
const PLAN = String(opt('plan', 'ref,tun-1')).split(',')
const REF = opt('ref', join(here, 'ref.mp4'))
const server = process.env.WMS_URL, token = process.env.WMS_TOKEN
if (!server || !token) { console.error('WMS_URL and WMS_TOKEN are needed'); process.exit(2) }
const METER = readFileSync(join(here, 'meter.js'), 'utf8')
const wait = (ms) => new Promise((d) => setTimeout(d, ms))
// A browser that stops answering (one that never starts, or a call it never returns) ends the run here, with what it
// was doing, rather than holding the job until its timeout: the plan's own time, and three minutes more.
const procs = []
const say = (m) => console.error(`rig ${browser}: ${m}`)
let doing = 'starting the browser'
const budget = PLAN_SECS() + 180
setTimeout(() => {
  say(`no answer after ${budget} s, while ${doing}`)
  for (const p of procs) try { p.kill('SIGKILL') } catch { /* gone */ }
  process.exit(3)
}, budget * 1000).unref()
function PLAN_SECS() { return PLAN.reduce((n, item) => n + Number(item.split('@')[1] ?? SECS) + (item.startsWith('pause') ? Number(item.split('@')[0].split(':')[1] || 10) : 0) + 15, 0) }
const width = PHONE ? 390 : 1280, height = PHONE ? 844 : 800
// Nothing of a test browser's may reach a person's screen as a crash dialogue.
const quiet = { ...process.env, MOZ_CRASHREPORTER_DISABLE: '1', MOZ_CRASHREPORTER: '0', MOZ_CRASHREPORTER_NO_REPORT: '1', MOZ_ENABLE_WAYLAND: '0' }
delete quiet.WAYLAND_DISPLAY

const find = (list) => list.filter(Boolean).find(existsSync)
const CHROMIUM = {
  edge: [process.env.LIVEAV_CHROMIUM, 'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe', 'C:/Program Files/Microsoft/Edge/Application/msedge.exe', '/usr/bin/microsoft-edge', '/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge'],
  chromium: [process.env.LIVEAV_CHROMIUM, process.env.WV_BROWSER, 'C:/Program Files/Google/Chrome/Application/chrome.exe', '/usr/bin/google-chrome', '/usr/bin/chromium', '/usr/bin/chromium-browser', '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'],
}
const FIREFOX = [process.env.LIVEAV_FIREFOX, 'C:/Program Files/Mozilla Firefox/firefox.exe', '/usr/bin/firefox', '/Applications/Firefox.app/Contents/MacOS/firefox']

// A link of 5 Mbit/s with 50 ms there and back, shared by every connection, each way.
function throttleProxy(target) {
  const u = new URL(target)
  const RATE = 5e6 / 8, DELAY = 25
  const lane = () => { let free = 0; return (n) => { const now = Date.now(); free = Math.max(free, now) + (n / RATE) * 1000; return free + DELAY - now } }
  const down = lane(), up = lane()
  const pipe = (from, to, after) => from.on('data', (b) => { from.pause(); setTimeout(() => { to.write(b); from.resume() }, after(b.length)) })
  const srv = net.createServer((c) => {
    const s = net.connect(Number(u.port || 80), u.hostname)
    pipe(c, s, up); pipe(s, c, down)
    const end = () => { c.destroy(); s.destroy() }
    c.on('error', end); s.on('error', end); c.on('close', end); s.on('close', end)
  })
  return new Promise((d) => srv.listen(0, '127.0.0.1', () => d(srv)))
}

// The reference clip, served here: a page with the clip, as a plain file plays. It starts only once the meter is
// listening (below), as on the TV page, where the meter has the video long before its stream starts.
function refServer() {
  const srv = createServer((q, s) => {
    if (q.url === '/ref.mp4') {
      const b = readFileSync(REF), m = /bytes=(\d+)-(\d*)/.exec(q.headers.range || '')
      if (m) { const a = +m[1], e = m[2] ? +m[2] : b.length - 1; s.writeHead(206, { 'Content-Type': 'video/mp4', 'Content-Range': `bytes ${a}-${e}/${b.length}`, 'Accept-Ranges': 'bytes' }); s.end(b.subarray(a, e + 1)); return }
      s.writeHead(200, { 'Content-Type': 'video/mp4', 'Accept-Ranges': 'bytes' }); s.end(b); return
    }
    s.writeHead(200, { 'Content-Type': 'text/html' }); s.end('<!doctype html><video src="/ref.mp4" playsinline style="width:640px"></video>')
  })
  return new Promise((d) => srv.listen(0, '127.0.0.1', () => d(srv)))
}

function cdpClient(url) {
  const sock = new WebSocket(url)
  let id = 0; const waiting = new Map(), handlers = new Map()
  sock.onmessage = (m) => { const d = JSON.parse(m.data); if (d.id && waiting.has(d.id)) { const [a, b] = waiting.get(d.id); waiting.delete(d.id); d.error ? b(new Error(JSON.stringify(d.error))) : a(d.result) } else handlers.get(d.method)?.(d.params) }
  const send = (method, params = {}) => new Promise((a, b) => { waiting.set(++id, [a, b]); sock.send(JSON.stringify({ id, method, params })) })
  return { sock, send, handlers, open: new Promise((d, f) => { sock.onopen = d; sock.onerror = f }) }
}

async function chromium(kind) {
  const exe = find(CHROMIUM[kind])
  if (!exe) throw new Error(`no ${kind} found: set LIVEAV_CHROMIUM`)
  const dir = mkdtempSync(join(process.env.LIVEAV_TMP || tmpdir(), 'liveav-'))
  // Muted at the speakers (--mute-audio): the meter reads the sound inside the page, through Web Audio, before it gets there.
  const proc = spawn(exe, [`--user-data-dir=${dir}`, '--remote-debugging-port=0', '--no-first-run', '--no-default-browser-check', '--autoplay-policy=no-user-gesture-required', '--mute-audio',
    '--disable-crash-reporter', '--disable-breakpad', '--disable-sync', '--disable-background-networking', '--disable-dev-shm-usage',
    '--disable-background-timer-throttling', '--disable-renderer-backgrounding', '--disable-backgrounding-occluded-windows',
    ...(HEADLESS ? ['--headless=new'] : []), `--window-size=${width + 16},${height + 120}`, 'about:blank'], { stdio: ['ignore', 'ignore', 'pipe'], env: quiet })
  procs.push(proc)
  const ws = await new Promise((ok, no) => {
    let err = ''; const t = setTimeout(() => no(new Error(`${kind} did not start: ${err}`)), 30000)
    proc.stderr.on('data', (d) => { err += d; const m = /DevTools listening on (ws:\/\/\S+)/.exec(err); if (m) { clearTimeout(t); ok(m[1]) } })
  })
  await wait(500)
  const list = await (await fetch(ws.replace('ws://', 'http://').replace(/\/devtools.*/, '') + '/json/list')).json()
  const c = cdpClient(list.find((t) => t.type === 'page').webSocketDebuggerUrl)
  await c.open
  const { send, handlers } = c
  await send('Page.enable'); await send('Runtime.enable')
  if (PHONE) {
    await send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 3, mobile: true })
    await send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 })
    await send('Emulation.setUserAgentOverride', { userAgent: 'Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/150.0.0.0 Mobile Safari/537.36' })
  }
  await send('Page.addScriptToEvaluateOnNewDocument', { source: METER })
  return {
    name: kind,
    async go(url) { const l = new Promise((d) => handlers.set('Page.loadEventFired', d)); await send('Page.navigate', { url }); await Promise.race([l, wait(15000)]) },
    async eval(expression) { const r = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true, userGesture: true }); if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description || r.exceptionDetails.text); return r.result.value },
    async close() { try { await send('Browser.close') } catch { /* gone */ } proc.kill(); await wait(500); try { rmSync(dir, { recursive: true, force: true }) } catch { /* held */ } },
  }
}

async function firefox() {
  const exe = find(FIREFOX)
  if (!exe) throw new Error('no Firefox found: set LIVEAV_FIREFOX')
  const dir = mkdtempSync(join(process.env.LIVEAV_TMP || tmpdir(), 'liveav-ff-'))
  writeFileSync(join(dir, 'user.js'), [
    'user_pref("media.autoplay.default", 0);', 'user_pref("media.autoplay.blocking_policy", 0);', 'user_pref("media.autoplay.block-webaudio", false);',
    // Silent at the speakers; the meter still reads the sound inside the page, through Web Audio.
    'user_pref("media.volume_scale", "0.0");',
    'user_pref("browser.shell.checkDefaultBrowser", false);', 'user_pref("datareporting.policy.dataSubmissionEnabled", false);', 'user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);',
    'user_pref("browser.aboutwelcome.enabled", false);', 'user_pref("browser.startup.homepage_override.mstone", "ignore");', 'user_pref("browser.crashReports.unsubmittedCheck.autoSubmit2", false);',
  ].join('\n'))
  const port = 9400 + Math.floor(Math.random() * 400)
  const proc = spawn(exe, ['--remote-debugging-port', String(port), '--profile', dir, '--no-remote', '--new-instance', ...(HEADLESS ? ['--headless'] : []),
    '-width', String(width + 16), '-height', String(height + 120), 'about:blank'], { stdio: ['ignore', 'ignore', 'pipe'], env: quiet })
  procs.push(proc)
  let c
  for (let i = 0; i < 60 && !c; i++) {
    await wait(500)
    try { const x = cdpClient(`ws://127.0.0.1:${port}/session`); await x.open; c = x } catch { /* not yet */ }
  }
  if (!c) throw new Error('Firefox did not start')
  let id = 0; const waiting = new Map()
  c.sock.onmessage = (m) => { const d = JSON.parse(m.data); if (d.id && waiting.has(d.id)) { const [a, b] = waiting.get(d.id); waiting.delete(d.id); d.type === 'error' ? b(new Error(d.error + ': ' + d.message)) : a(d.result) } }
  const send = (method, params = {}) => new Promise((a, b) => { waiting.set(++id, [a, b]); c.sock.send(JSON.stringify({ id, method, params })) })
  await send('session.new', { capabilities: {} })
  const context = (await send('browsingContext.getTree', {})).contexts[0].context
  if (PHONE) await send('browsingContext.setViewport', { context, viewport: { width, height }, devicePixelRatio: 3 })
  await send('script.addPreloadScript', { functionDeclaration: `() => { ${METER} }` })
  return {
    name: 'firefox',
    // A page that sends itself on while loading aborts the navigation that brought it: a load all the same.
    async go(url) { try { await send('browsingContext.navigate', { context, url, wait: 'complete' }) } catch (e) { if (!/NS_BINDING_ABORTED/.test(String(e))) throw e; await wait(1500) } },
    async eval(expression) {
      const r = await send('script.evaluate', { expression: `(async () => JSON.stringify(await (${expression})))()`, target: { context }, awaitPromise: true, userActivation: true })
      if (r.type === 'exception') throw new Error(r.exceptionDetails.text)
      return r.result.value === undefined ? undefined : JSON.parse(r.result.value)
    },
    async close() { try { await send('browser.close') } catch { /* gone */ } proc.kill(); await wait(500); try { rmSync(dir, { recursive: true, force: true }) } catch { /* held */ } },
  }
}

// analysePages: each page on its own clock; the reference clip's offset carried to the pages after it.
export function analysePages(res) {
  let baseMs = null
  const all = []
  for (const p of res.pages) {
    const a = analyse({ ...res, steps: p.steps, tm: p.tm, baseMs })
    if (a.baseMs != null) baseMs = a.baseMs
    all.push(a)
  }
  return { browser: res.browser, layout: res.phone ? 'phone' : 'desktop', link: res.throttle ? '5 Mbit/s, 50 ms' : 'fast', baseMs, steps: all.flatMap((a) => a.steps), ok: all.length > 0 && all.every((a) => a.ok) }
}

let base = server
const proxy = THROTTLE ? await throttleProxy(server) : null
if (proxy) base = `http://127.0.0.1:${proxy.address().port}`
const ref = PLAN.some((p) => p.split('@')[0] === 'ref') ? await refServer() : null
const b = browser === 'firefox' ? await firefox() : await chromium(browser === 'edge' ? 'edge' : 'chromium')
const result = { browser: b.name, throttle: THROTTLE, phone: PHONE, headless: HEADLESS, secs: SECS, plan: PLAN, pages: [] }
// Each page load starts a new page clock and record: what one page saw is kept before the next loads.
let page = { steps: [] }
const harvest = async () => {
  if (!page.steps.length) return
  page.tm = await b.eval(`(() => { const t = window.__tm; return { frames: t.frames, beeps: t.beeps, sound: t.sound, samples: t.samples, ev: t.ev.map((e) => ({ ...e })), marks: t.marks } })()`)
  result.pages.push(page)
  page = { steps: [] }
}
const go = async (u) => { await harvest(); await b.go(u) }
const now = () => b.eval('performance.now()')
doing = 'signing in'
try {
  await b.go(base + '/legal')
  await b.eval(`(localStorage.setItem('wms.token', ${JSON.stringify(token)}), localStorage.setItem('wms.tvmode', '0'), true)`)
  for (const item of PLAN) {
    const [step, secs = SECS] = item.split('@')
    doing = `step ${step}`
    say(doing)
    if (step === 'ref') {
      await go(`http://127.0.0.1:${ref.address().port}/`)
      // Played once the meter has taken its sound. Taken while it already plays, the sound reaches the meter by
      // another way: in Chromium about 25 ms later than a stream the meter had from the start, which then read as
      // that much sound ahead on every channel.
      // Never waits more than 10 s for the meter, nor 5 s for play() to answer: a clip that didn't play shows as too
      // few flashes, not as a run that never ends.
      await b.eval(`new Promise((ok) => { const v = document.querySelector('video'), t0 = performance.now(); const t = setInterval(() => { if (window.__tm?.video !== v && performance.now() - t0 < 10000) return; clearInterval(t); setTimeout(() => ok(false), 5000); v.play().then(() => ok(true), () => ok(false)) }, 20) })`)
      page.steps.push({ step, kind: 'ref', t0: await now() })
    } else if (step === 'up' || step === 'down') {
      const t0 = await now()
      await b.eval(`document.dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(step === 'up' ? 'PageUp' : 'PageDown')}, bubbles: true }))`)
      page.steps.push({ step, kind: 'warm', t0 })
    } else if (step.startsWith('pause')) {
      await b.eval(`document.querySelector('video').pause()`)
      await wait(Number(step.split(':')[1] || 10) * 1000)
      const t0 = await now()
      await b.eval(`document.querySelector('video').play()`)
      page.steps.push({ step, kind: 'resume', t0 })
    } else {
      await go(base + '/tv/watch/' + step)
      page.steps.push({ step, kind: 'cold', t0: await now() })
    }
    await wait(Number(secs) * 1000)
  }
  doing = 'reading the recording'
  await harvest()
} finally {
  doing = 'closing the browser'
  try { await b.go('about:blank') } catch { /* gone */ } // the page says it's leaving, so the next run is a cold tune-in
  await wait(1500)
  await b.close()
  proxy?.close()
  ref?.close()
}
mkdirSync(dirname(out), { recursive: true })
writeFileSync(out, JSON.stringify(result))
const a = analysePages(result)
console.log(JSON.stringify(a))
process.exit(a.ok ? 0 : 1)
