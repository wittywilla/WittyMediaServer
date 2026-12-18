// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// The web app in headless Chromium: it loads, a person signs in through its form, and Home is drawn from the
// server's screens. Every sound is muted: Chromium runs with --mute-audio, and every media element is muted and
// silenced before the page's own code runs.
//
//   node check.mjs '{"url": "http://127.0.0.1:PORT/", "name": "...", "password": "...", "titles": [...], "out": "dir"}'
//
// Prints one JSON object: what it saw. The Python scenario decides what passed.
import { chromium } from 'playwright'
import { mkdirSync } from 'node:fs'
import { join } from 'node:path'

const args = JSON.parse(process.argv[2])
mkdirSync(args.out, { recursive: true })
const seen = { loaded: false, signedIn: false, screens: [], menu: [], titles: [], consoleErrors: [], failed: [], missing: [], steps: [] }

const browser = await chromium.launch({ args: ['--mute-audio', '--autoplay-policy=user-gesture-required'] })
try {
  const context = await browser.newContext({ viewport: { width: 1600, height: 900 } })
  await context.addInitScript(() => {
    const quiet = (m) => { m.volume = 0; m.defaultMuted = true }
    const play = HTMLMediaElement.prototype.play
    HTMLMediaElement.prototype.play = function () { quiet(this); return play.call(this) }
    Object.defineProperty(HTMLMediaElement.prototype, 'muted', { get () { return true }, set () {}, configurable: true })
    new MutationObserver((records) => {
      for (const r of records) for (const n of r.addedNodes) if (n instanceof HTMLMediaElement) quiet(n)
    }).observe(document, { childList: true, subtree: true })
  })
  const page = await context.newPage()
  page.on('console', (m) => {
    if (m.type() !== 'error') return
    // A failed load names no address in its text: the location does.
    const where = m.location() && m.location().url ? ` (${m.location().url})` : ''
    seen.consoleErrors.push((m.text() + where).slice(0, 400))
  })
  page.on('pageerror', (e) => seen.consoleErrors.push(String(e).slice(0, 300)))
  page.on('response', (r) => {
    const u = new URL(r.url())
    if (u.pathname.startsWith('/api/v2/screens/')) seen.screens.push({ path: u.pathname, status: r.status() })
    if (u.pathname === '/api/v2/menu') seen.menu.push({ status: r.status() })
    if (u.pathname.startsWith('/api/') && r.status() >= 500) seen.failed.push({ path: u.pathname, status: r.status() })
    // Anything the page asked for that isn't there: a missing file or route the app expects.
    if (r.status() === 404) seen.missing.push(u.pathname)
  })

  const first = await page.goto(args.url, { waitUntil: 'networkidle', timeout: 60000 })
  seen.loaded = !!first && first.ok()
  seen.steps.push(`opened ${args.url}: ${first && first.status()}`)
  await page.screenshot({ path: join(args.out, '1-opened.png') })

  // Who's watching? first, when the server shows profiles: go to the name and password form.
  const other = page.getByRole('button', { name: 'Sign in with another account' })
  if (await other.isVisible().catch(() => false)) { await other.click(); seen.steps.push('chose another account') }
  const name = page.getByLabel('Name to sign in with')
  await name.waitFor({ timeout: 20000 })
  await name.fill(args.name)
  await page.getByLabel('Password').fill(args.password)
  await page.getByRole('button', { name: 'Sign in', exact: true }).click()
  await page.getByLabel('Password').waitFor({ state: 'detached', timeout: 20000 }).then(
    () => { seen.signedIn = true },
    () => {},
  )
  seen.steps.push(`signed in: ${seen.signedIn}`)
  await page.waitForLoadState('networkidle', { timeout: 30000 }).catch(() => {})
  // Home may draw its rows after the first answer: give it a moment, then read what a person sees.
  await page.waitForTimeout(3000)
  const text = await page.locator('body').innerText()
  seen.titles = args.titles.filter((t) => text.includes(t))
  seen.url = page.url()
  await page.screenshot({ path: join(args.out, '2-home.png'), fullPage: true })
  // Nothing may be making a sound: no media element plays with a volume.
  seen.unmuted = await page.evaluate(() => [...document.querySelectorAll('audio,video')].filter((m) => !m.paused && m.volume > 0).length)
} catch (e) {
  seen.error = String(e).slice(0, 500)
} finally {
  await browser.close()
}
process.stdout.write(JSON.stringify(seen))
