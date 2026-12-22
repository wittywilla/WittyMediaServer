// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A small driver for a headless Chromium browser, using nothing beyond Node. No window opens.
// The web client's browser scripts use this copy (from WittyVisualizer's tests/cdp.mjs), so they
// run from any checkout, a worktree included, with no sibling repository beside it.
//   const b = await launch({ software: true }); const p = await b.open(url); await p.eval('1+1')
import { spawn } from 'node:child_process'
import { existsSync, mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

const BROWSERS = [
  process.env.WV_BROWSER,
  'C:/Program Files/Google/Chrome/Application/chrome.exe',
  'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe',
  'C:/Program Files/Microsoft/Edge/Application/msedge.exe',
  '/usr/bin/chromium', '/usr/bin/chromium-browser', '/usr/bin/google-chrome',
  '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', '/Applications/Chromium.app/Contents/MacOS/Chromium',
  '/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge', '/Applications/Brave Browser.app/Contents/MacOS/Brave Browser',
].filter(Boolean)

export async function launch({ software = false, width = 1280, height = 720, args = [], tmp, startMs = 20000 } = {}) {
  const exe = BROWSERS.find(existsSync)
  if (!exe) throw new Error('no Chromium browser found; set WV_BROWSER')
  const dir = mkdtempSync(join(tmp || tmpdir(), 'wv-browser-'))
  const flags = [
    '--headless=new', `--user-data-dir=${dir}`, '--disable-features=MacAppCodeSignClone', '--remote-debugging-port=0', '--no-first-run', '--no-default-browser-check', '--mute-audio',
    '--autoplay-policy=no-user-gesture-required', `--window-size=${width},${height}`, '--disable-background-networking', '--disable-sync',
    ...(software ? ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--disable-gpu-rasterization'] : ['--enable-gpu', '--use-angle=default', '--ignore-gpu-blocklist']),
    ...args, 'about:blank',
  ]
  const proc = spawn(exe, flags, { stdio: ['ignore', 'ignore', 'pipe'] })
  // A script that ends before close() (a failed check, Ctrl-C) mustn't leave the browser running: an orphaned headless
  // Chrome holds memory, and on a Mac each one also keeps a copy of the app in the temp folder.
  const kill = () => { try { proc.kill('SIGKILL') } catch { /* already gone */ } try { rmSync(dir, { recursive: true, force: true }) } catch { /* held */ } }
  process.once('exit', kill)
  for (const sig of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.once(sig, () => { kill(); process.exit(130) })
  const ws = await new Promise((resolve, reject) => {
    let err = ''
    const t = setTimeout(() => reject(new Error('the browser did not start: ' + err)), startMs)
    proc.stderr.on('data', (d) => {
      err += d
      const m = /DevTools listening on (ws:\/\/\S+)/.exec(err)
      if (m) { clearTimeout(t); resolve(m[1]) }
    })
  })
  const http = ws.replace('ws://', 'http://').replace(/\/devtools.*/, '')
  return {
    async open(url) {
      const t = await (await fetch(`${http}/json/new?${encodeURIComponent('about:blank')}`, { method: 'PUT' })).json()
      const page = await connect(t.webSocketDebuggerUrl)
      await page.send('Page.enable'); await page.send('Runtime.enable'); await page.send('DOM.enable')
      if (url) await page.go(url)
      return page
    },
    async close() {
      proc.kill()
      await new Promise((d) => setTimeout(d, 400))
      try { rmSync(dir, { recursive: true, force: true }) } catch { /* the browser still holds a file */ }
    },
  }
}

async function connect(url) {
  const ws = new WebSocket(url)
  await new Promise((d, f) => { ws.onopen = d; ws.onerror = f })
  let id = 0
  const waiting = new Map(), logs = []
  const handlers = new Map()
  ws.onmessage = (m) => {
    const d = JSON.parse(m.data)
    if (d.id && waiting.has(d.id)) {
      const [ok, no] = waiting.get(d.id); waiting.delete(d.id)
      d.error ? no(new Error(JSON.stringify(d.error))) : ok(d.result)
    } else if (d.method === 'Runtime.consoleAPICalled') logs.push(`${d.params.type}: ${d.params.args.map((a) => a.value ?? a.description).join(' ')}`)
    else if (d.method === 'Runtime.exceptionThrown') logs.push('exception: ' + (d.params.exceptionDetails.exception?.description || d.params.exceptionDetails.text))
    handlers.get(d.method)?.(d.params)
  }
  const send = (method, params = {}) => new Promise((ok, no) => { waiting.set(++id, [ok, no]); ws.send(JSON.stringify({ id, method, params })) })
  const page = {
    send, logs,
    on(method, fn) { handlers.set(method, fn) },
    async go(url) {
      const loaded = new Promise((d) => handlers.set('Page.loadEventFired', d))
      await send('Page.navigate', { url })
      await loaded
    },
    async eval(expression) {
      const r = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true, userGesture: true })
      if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description || r.exceptionDetails.text)
      return r.result.value
    },
    async until(expression, ms = 40000, what = expression) {
      const end = Date.now() + ms
      for (;;) {
        const v = await page.eval(`!!(${expression})`)
        if (v) return v
        if (Date.now() > end) throw new Error('timed out waiting for ' + what)
        await new Promise((d) => setTimeout(d, 100))
      }
    },
    async shot() { return Buffer.from((await send('Page.captureScreenshot', { format: 'png' })).data, 'base64') },
    async key(key, code = key) {
      await send('Input.dispatchKeyEvent', { type: 'keyDown', key, code, windowsVirtualKeyCode: key.length === 1 ? key.toUpperCase().charCodeAt(0) : undefined })
      await send('Input.dispatchKeyEvent', { type: 'keyUp', key, code })
    },
    close() { ws.close() },
  }
  return page
}

/** Signs a page of the server in, as the app does after signing in: the page keeps the token as its own cookie. */
export async function keepSignIn(page, token) {
  const status = await page.eval(`fetch('/api/v2/sessions/cookie', { method: 'POST', credentials: 'same-origin', headers: { Authorization: ${JSON.stringify('Bearer ' + token)} } }).then((r) => r.status)`)
  if (status !== 204) throw new Error(`the page couldn't be signed in: HTTP ${status}`)
}
