// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A small headless Firefox driver over WebDriver BiDi (Firefox's own remote protocol), nothing to install.
// The page object matches web/scripts/cdp.mjs's where codec-matrix.mjs uses it: go, eval, logs.
// FF_BROWSER names the Firefox to run (default: the usual Windows, Linux and macOS places).
import { spawn } from 'node:child_process'
import { existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

const EXE = [process.env.FF_BROWSER, 'C:/Program Files/Mozilla Firefox/firefox.exe', '/usr/bin/firefox', '/usr/lib/firefox/firefox', '/Applications/Firefox.app/Contents/MacOS/firefox'].filter(Boolean).find((p) => existsSync(p)) || 'firefox'

export async function launch({ width = 1280, height = 720 } = {}) {
  const dir = mkdtempSync(join(tmpdir(), 'ff-matrix-'))
  // autoplay with sound allowed, as a person who pressed Play
  writeFileSync(join(dir, 'user.js'), [
    'user_pref("media.autoplay.default", 0);', 'user_pref("media.autoplay.blocking_policy", 0);',
    'user_pref("media.volume_scale", "0.0");', // silent at the speakers: the page still plays and decodes the sound
    'user_pref("browser.shell.checkDefaultBrowser", false);', 'user_pref("datareporting.policy.dataSubmissionEnabled", false);',
    'user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);', 'user_pref("app.update.disabledForTesting", true);',
  ].join('\n'))
  const port = 9300 + Math.floor(Math.random() * 500)
  const proc = spawn(EXE, ['-headless', '-no-remote', '-profile', dir, `--remote-debugging-port=${port}`, `--width=${width}`, `--height=${height}`, 'about:blank'], { stdio: ['ignore', 'pipe', 'pipe'] })
  const kill = () => { try { proc.kill('SIGKILL') } catch { /* gone */ } try { rmSync(dir, { recursive: true, force: true }) } catch { /* held */ } }
  process.once('exit', kill)
  await new Promise((resolve, reject) => {
    let err = ''
    const t = setTimeout(() => reject(new Error('firefox did not start: ' + err.slice(-400))), 90000)
    const on = (d) => { err += d; if (/WebDriver BiDi listening/.test(err)) { clearTimeout(t); resolve() } }
    proc.stderr.on('data', on); proc.stdout.on('data', on)
  })
  const ws = new WebSocket(`ws://127.0.0.1:${port}/session`)
  await new Promise((d, f) => { ws.onopen = d; ws.onerror = f })
  let id = 0
  const waiting = new Map(), logs = []
  ws.onmessage = (m) => {
    const d = JSON.parse(m.data)
    if (d.id && waiting.has(d.id)) {
      const [ok, no] = waiting.get(d.id); waiting.delete(d.id)
      d.type === 'error' ? no(new Error(d.error + ': ' + d.message)) : ok(d.result)
    } else if (d.method === 'log.entryAdded') logs.push(`${d.params.level}: ${d.params.text}`)
    else if (d.method === 'network.beforeRequestSent' && d.params.request.method !== 'GET') logs.push(`net: ${d.params.request.method} ${d.params.request.url.replace(/\?.*/, '')}`)
  }
  const send = (method, params = {}) => new Promise((ok, no) => { waiting.set(++id, [ok, no]); ws.send(JSON.stringify({ id, method, params })) })
  await send('session.new', { capabilities: {} })
  await send('session.subscribe', { events: ['log.entryAdded', 'network.beforeRequestSent'] })
  const caps = await send('browsingContext.getTree', {})
  const context = caps.contexts[0].context
  const page = {
    logs,
    async send(method, params) {
      if (method === 'Page.addScriptToEvaluateOnNewDocument') return send('script.addPreloadScript', { functionDeclaration: `() => { ${params.source} }` })
    },
    async go(url) {
      for (let i = 0; i < 4; i++) {
        try { await send('browsingContext.navigate', { context, url, wait: 'complete' }) } catch (e) { if (!/NS_BINDING_ABORTED|navigation canceled|aborted/i.test(e.message)) throw e }
        await new Promise((d) => setTimeout(d, 1000))
        const at = await page.eval('location.href').catch(() => '')
        if (at.split('?')[0] === url.split('?')[0] || i === 3) return
      }
    },
    async eval(expression) {
      const r = await send('script.evaluate', { expression: `(async () => JSON.stringify(await (0, eval)(${JSON.stringify(expression)})))()`, target: { context }, awaitPromise: true, userActivation: true })
      if (r.type === 'exception') throw new Error(r.exceptionDetails.text)
      const v = r.result.value
      return v === undefined ? undefined : JSON.parse(v)
    },
  }
  return {
    async open(url) { if (url) await page.go(url); return page },
    async close() { try { await send('browser.close', {}) } catch { /* closing */ } await new Promise((d) => setTimeout(d, 500)); kill() },
  }
}
