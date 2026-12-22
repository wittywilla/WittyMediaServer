// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Post-update setup end to end on the web (docs/POST-UPDATE-SETUP.md), in a headless browser, against the built web
// client (web/dist) and a stand-in for the server's API in this script that keeps the server's post-update state:
// three modules made for an older server (one with an update, one withdrawn with a replacement, one with no version
// yet), the 503 for everyone else, and What's new. The server's own half is held by internal/server/post_update_test.go.
//
// Admin: Continue stays off and says how many are left; Update, Switch and Remove each take a module off the list;
// What's new shows, its toggle turns it off for this admin, and Done finishes. A second update: What's new is left
// out for that admin. A module with no version for this server yet can be kept off for now, which lets setup finish;
// once a version is out, the banner offers Update. Everyone else: the waiting page, which carries on by itself once
// setup is finished. First-time
// setup's own Modules step has the same address, /setup/modules, and the wizard draws it there, not this page (#1009).
// No window opens.
//
//   npm run build && node scripts/test-post-update.mjs [out-folder]
import { createServer } from 'node:http'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { extname, join, normalize } from 'node:path'
import { fileURLToPath } from 'node:url'
const { launch } = await import('./cdp.mjs')

const dist = fileURLToPath(new URL('../dist/', import.meta.url))
const [out = ''] = process.argv.slice(2)
if (out) mkdirSync(out, { recursive: true })
if (!existsSync(join(dist, 'index.html'))) { console.error('Build the web client first: npm run build'); process.exit(2) }
const TYPES = { '.js': 'text/javascript', '.css': 'text/css', '.html': 'text/html', '.svg': 'image/svg+xml', '.png': 'image/png', '.woff2': 'font/woff2', '.json': 'application/json', '.ico': 'image/x-icon', '.webmanifest': 'application/manifest+json' }

const SERVER = 'Riverside Media'
const ADMIN = { id: 1, name: 'willow', displayName: 'Willow', kind: 'adult', isAdmin: true }
const SAM = { id: 2, name: 'sam', displayName: 'Sam', kind: 'adult', isAdmin: false }
const CARDS = [
  { id: 'a', version: '0.9', title: 'Modules made for this version', body: 'Every module now has a version built for 0.9.', link: '/settings/modules', linkLabel: 'Show me' },
  { id: 'b', version: '0.9', title: 'Setup after an update', body: 'After a big update, an admin checks the modules first.' },
]
const fresh = () => [
  { id: 'wittyplay', name: 'WittyPlay', version: '0.8.2', situation: 'needs-update', offer: '0.9.0' },
  { id: 'wittyphotos', name: 'WittyPhotos', version: '0.8.1', situation: 'withdrawn', offer: '0.9.1' },
  { id: 'wittykaraoke', name: 'WittyKaraoke', version: '0.8.0', situation: 'not-ready' },
]

// The stand-in's state, as the server keeps it.
const st = { pending: true, onboarding: false, modules: fresh(), hidden: false, user: ADMIN, finished: 0, installs: [], removes: [], keptOff: [], run: null, asked: 0, checkedAt: Date.now(), checks: 0, onCheck: null }
// What GET /api/setup/post-update answers: left counts only what still holds setup up, not a module kept off.
const view = () => ({ pending: st.pending, from: '0.8.5-alpha', version: '0.9.0-alpha', server: SERVER, modules: st.modules, left: st.modules.filter((x) => !x.keptOff).length, whatsNew: st.hidden ? [] : CARDS, whatsNewHidden: st.hidden, checkedAt: st.checkedAt })
function api(path, method, body, res) {
  const json = (code, b) => { res.writeHead(code, { 'Content-Type': 'application/json' }); res.end(JSON.stringify(b)) }
  const state = st.pending ? 'post-update' : 'done'
  if (path === '/api/status') return json(200, { name: 'WittyMediaServer', version: '0.9.0-alpha', setupRequired: false, onboarding: st.onboarding, pickerLocal: true, user: st.user, brandName: SERVER, legalAck: true, setupState: state })
  if (path === '/api/capabilities') st.asked++
  if (path === '/api/capabilities') return json(200, { setupState: state, setupRequired: st.pending })
  if (path === '/api/me/whatsnew') {
    if (method === 'PUT') st.hidden = !!JSON.parse(body || '{}').hidden
    return json(200, { hidden: st.hidden })
  }
  const admin = st.user?.isAdmin
  const open = path === '/api/me' || path.startsWith('/api/me/') && admin || path.startsWith('/api/setup/') || path.startsWith('/api/modules') && admin || path.startsWith('/api/modulestore') && admin
  if (st.pending && !open && !admin) return json(503, { error: 'post_update_required', code: 'post_update_required', server: SERVER, finishAt: '/setup/update' })
  if (path === '/api/setup/post-update') {
    if (!admin) return json(403, { error: 'admin only' })
    return json(200, view())
  }
  // Keep it off for now: only a module with nothing to update it to. It stays listed, and no longer holds setup up.
  const ko = /^\/api\/setup\/post-update\/modules\/([a-z0-9-]+)\/keep-off$/.exec(path)
  if (ko && method === 'POST') {
    const m = st.modules.find((x) => x.id === ko[1])
    if (!m || !['not-ready', 'offline', 'refused'].includes(m.situation)) return json(409, { error: 'This module has a version to update or switch to: update it or remove it.' })
    m.keptOff = true; st.keptOff.push(m.id)
    return json(200, view())
  }
  if (path === '/api/setup/post-update/finish' && method === 'POST') {
    const left = st.modules.filter((x) => !x.keptOff).length
    if (left) return json(409, { error: `${left} modules still need a choice`, left })
    st.pending = false; st.finished++
    return json(200, { pending: false, modules: [], left: 0, whatsNew: [], whatsNewHidden: st.hidden, version: '0.9.0-alpha', server: SERVER })
  }
  if (path === '/api/modulestore/install' && method === 'POST') {
    const { id } = JSON.parse(body || '{}')
    const m = st.modules.find((x) => x.id === id)
    st.installs.push(id)
    st.modules = st.modules.filter((x) => x.id !== id)
    st.run = { id: 'r' + st.installs.length, kind: 'install', started: Date.now(), finished: Date.now(), items: [{ id, name: m?.name || id, from: m?.version, to: m?.offer, state: 'done' }], updated: 1, failed: 0, skipped: 0 }
    return json(202, st.run)
  }
  if (path === '/api/modulestore/run') return json(200, st.run ? { run: st.run } : {})
  // Check now: the server looks at the catalogue; onCheck is what that look finds.
  if (path === '/api/modules/check' && method === 'POST') { st.checks++; st.checkedAt = Date.now(); st.onCheck?.(); st.onCheck = null; return json(200, {}) }
  // First-time setup draws its Modules step when the server answers with its modules.
  if (path === '/api/modules' && st.onboarding) return json(200, { modules: [] })
  // Remove on the step: a library that needs WittyKaraoke is kept, waiting for it.
  const rm = /^\/api\/setup\/post-update\/modules\/([a-z0-9-]+)\/remove$/.exec(path)
  if (rm && method === 'POST') { st.removes.push(rm[1]); st.modules = st.modules.filter((x) => x.id !== rm[1]); return json(200, { kept: rm[1] === 'wittykaraoke' ? ['Karaoke nights'] : [] }) }
  return json(404, { error: 'not found' })
}
const server = createServer((req, res) => {
  const url = new URL(req.url, 'http://x')
  if (url.pathname.startsWith('/api/')) { let b = ''; req.on('data', (c) => { b += c }); return req.on('end', () => api(url.pathname, req.method, b, res)) }
  let file = normalize(join(dist, decodeURIComponent(url.pathname)))
  if (!file.startsWith(normalize(dist)) || !extname(file)) file = join(dist, 'index.html')
  const gz = !existsSync(file) && existsSync(file + '.gz')
  if (!gz && !existsSync(file)) file = join(dist, 'index.html')
  res.writeHead(200, { 'Content-Type': TYPES[extname(file)] || 'application/octet-stream', ...(gz ? { 'Content-Encoding': 'gzip' } : {}) })
  res.end(readFileSync(gz ? file + '.gz' : file))
})
await new Promise((d) => server.listen(0, '127.0.0.1', d))
const base = `http://127.0.0.1:${server.address().port}`

const results = []
const expect = (what, ok, detail = '') => { results.push(`${ok ? 'ok  ' : 'FAIL'} ${what}${ok ? '' : ' ' + JSON.stringify(detail)}`); if (!ok) process.exitCode = 1 }
const browser = await launch({ software: true, width: 1366, height: 768, args: process.env.CI ? ['--no-sandbox'] : [] })
const shot = async (page, name) => { if (out) writeFileSync(join(out, `post-update-${name}.png`), await page.shot()) }
const click = (page, text) => page.eval(`(() => { const b = [...document.querySelectorAll('button')].find((x) => x.textContent.trim() === ${JSON.stringify(text)} && !x.disabled); if (!b) return false; b.click(); return true })()`)
const clickIn = (page, module, text) => page.eval(`(() => { const b = [...document.querySelectorAll('[data-module=${JSON.stringify(module)}] button')].find((x) => x.textContent.trim() === ${JSON.stringify(text)} && !x.disabled); if (!b) return false; b.click(); return true })()`)
const rows = (page) => page.eval(`document.querySelectorAll('.pu-row').length`)
const continueOff = (page) => page.eval(`[...document.querySelectorAll('button')].find((x) => x.textContent.trim() === 'Continue')?.disabled`)
const text = (page) => page.eval("document.body ? document.body.innerText : ''")

try {
  // ---- The admin's first update.
  {
    const page = await browser.open()
    await page.send('Emulation.setDeviceMetricsOverride', { width: 1366, height: 768, deviceScaleFactor: 1, mobile: false })
    await page.go(base + '/')
    await page.until(`location.pathname === '/setup/update' && document.querySelectorAll('.pu-row').length === 3`, 15000, 'the Modules step')
    await shot(page, '1-modules')
    expect('signing in opens /setup/update', true)
    expect('Continue is off while modules are left', await continueOff(page) === true)
    expect('it says how many are left', /3 modules still need a choice/.test(await text(page)))
    expect('there is no Skip on the Modules step', !/\bSkip\b/.test(await text(page)))
    expect('Update on the one with an update', await clickIn(page, 'wittyplay', 'Update'))
    await page.until(`document.querySelectorAll('.pu-row').length === 2`, 15000, 'WittyPlay updated')
    expect('then two are left', /2 modules still need a choice/.test(await text(page)) && await continueOff(page) === true)
    expect('Switch on the withdrawn one', await clickIn(page, 'wittyphotos', 'Switch to 0.9.1'))
    await page.until(`document.querySelectorAll('.pu-row').length === 1`, 15000, 'WittyPhotos switched')
    expect('the one with no version only offers Remove', !(await clickIn(page, 'wittykaraoke', 'Update')) && /data are kept/.test(await text(page)))
    expect('every Remove is named Remove and described by the promise to keep the data', await page.eval(`[...document.querySelectorAll('.pu-row')].every((r) => { const b = [...r.querySelectorAll('button')].find((x) => x.textContent.trim() === 'Remove'); return b && !b.title && !b.getAttribute('aria-label') && /data are kept/.test(document.getElementById(b.getAttribute('aria-describedby'))?.textContent || '') })`))
    expect('Remove', await clickIn(page, 'wittykaraoke', 'Remove'))
    await page.until(`/All your modules are ready/.test((document.body?.innerText || ''))`, 15000, 'every module handled')
    expect('installs went through the store', st.installs.join() === 'wittyplay,wittyphotos', st.installs)
    expect('remove went through the step, keeping the data', st.removes.join() === 'wittykaraoke', st.removes)
    expect('it says the library that needs it is kept', /Your library Karaoke nights is kept\. It waits for WittyKaraoke/.test(await text(page)))
    await new Promise((d) => setTimeout(d, 2500))
    expect('and stays to be read, with Continue on, rather than moving on by itself', /Karaoke nights is kept/.test(await text(page)) && await continueOff(page) === false)
    expect('the server was not finished before What\'s new', st.finished === 0)
    // With nothing left, it moves on by itself (or Continue does).
    await click(page, 'Continue')
    await page.until(`document.querySelectorAll('.pu-new').length === 2`, 15000, "What's new")
    await shot(page, '2-whatsnew')
    expect("What's new shows its cards", true)
    await page.eval(`document.querySelector('[role=switch]').click()`)
    await page.until(`document.querySelector('[role=switch]').getAttribute('aria-checked') === 'true'`, 5000, 'the toggle')
    await new Promise((d) => setTimeout(d, 300))
    expect("the toggle turns What's new off for this admin", st.hidden === true)
    expect('Done', await click(page, 'Done'))
    await page.until(`location.pathname === '/'`, 15000, 'finished')
    expect('Done finishes setup', st.finished === 1 && !st.pending)
    page.close()
  }
  // ---- A second update: What's new is left out for this admin; Modules still runs.
  {
    st.pending = true; st.modules = fresh().slice(2); st.run = null
    const page = await browser.open()
    await page.send('Emulation.setDeviceMetricsOverride', { width: 1366, height: 768, deviceScaleFactor: 1, mobile: false })
    await page.go(base + '/')
    await page.until(`document.querySelectorAll('.pu-row').length === 1`, 15000, 'the Modules step again')
    expect('the Modules step runs although What\'s new is off', true)
    expect('one step only', !/Step 1 of 2/.test(await text(page)))
    await clickIn(page, 'wittykaraoke', 'Remove')
    await page.until(`/All your modules are ready/.test((document.body?.innerText || ''))`, 15000, 'removed')
    // Its library was kept, so the step stays to be read; Continue finishes (no What's new).
    await click(page, 'Continue')
    await page.until(`location.pathname === '/' && !document.querySelector('.pu-row')`, 15000, 'finished again')
    expect("finishing skips What's new", st.finished === 2 && !st.pending)
    page.close()
  }
  // ---- The step opens on an old look at the catalogue: it looks again first, and a version published since shows as
  // Update. On a fresh look it doesn't ask.
  {
    st.pending = true; st.modules = fresh().slice(2); st.run = null; st.user = ADMIN
    st.checkedAt = Date.now() - 60 * 60_000
    st.onCheck = () => { st.modules = [{ ...fresh()[2], situation: 'needs-update', offer: '0.9.0' }] }
    const checks = st.checks
    const page = await browser.open()
    await page.send('Emulation.setDeviceMetricsOverride', { width: 1366, height: 768, deviceScaleFactor: 1, mobile: false })
    await page.go(base + '/')
    await page.until(`[...document.querySelectorAll('.pu-row button')].some((b) => b.textContent.trim() === 'Update')`, 15000, 'Update after the look')
    // At least once: on a slow machine the step may open twice before the first look is answered.
    expect('on an old look, the step looks at the catalogue when it opens', st.checks > checks, st.checks - checks)
    expect('and a version published since is offered as Update', await page.eval(`document.querySelector('.pu-row').dataset.situation`) === 'needs-update')
    page.close()
    st.modules = fresh().slice(2); st.onCheck = null
    const looked = st.checks
    const page2 = await browser.open()
    await page2.go(base + '/')
    await page2.until(`document.querySelectorAll('.pu-row').length === 1`, 15000, 'the step on a fresh look')
    await new Promise((d) => setTimeout(d, 1500))
    expect('on a fresh look, it does not ask again', st.checks === looked, st.checks - looked)
    page2.close()
  }
  // ---- Nothing to update it to yet: Keep it off for now, and setup can be finished. Nothing is removed.
  {
    st.pending = true; st.modules = fresh().slice(2); st.run = null; st.user = ADMIN
    const removes = st.removes.length, finished = st.finished
    const page = await browser.open()
    await page.send('Emulation.setDeviceMetricsOverride', { width: 1366, height: 768, deviceScaleFactor: 1, mobile: false })
    await page.go(base + '/')
    await page.until(`document.querySelectorAll('.pu-row').length === 1`, 15000, 'the Modules step with one not ready')
    expect('Continue is off until it has a choice', await continueOff(page) === true)
    expect('Keep it off for now on the one with no version', await clickIn(page, 'wittykaraoke', 'Keep it off for now'))
    await page.until(`!!document.querySelector('[data-module=wittykaraoke][data-kept-off]')`, 15000, 'kept off')
    await shot(page, '6-kept-off')
    expect('the row says it is kept off, and nothing was removed', /Kept off for now/.test(await text(page)) && st.removes.length === removes && st.keptOff.includes('wittykaraoke'))
    expect('Continue is on with it kept off', await continueOff(page) === false && !/still needs? a choice/.test(await text(page)))
    await click(page, 'Continue')
    await page.until(`location.pathname === '/' && !document.querySelector('.pu-row')`, 15000, 'finished with it kept off')
    expect('setup finishes with a module kept off', st.finished === finished + 1 && !st.pending)
    page.close()
  }
  // ---- Before setup is finished, one more look at the catalogue: a version found for a module kept off puts it back
  // on the step, with Update, rather than finishing without it. The step says when it last looked, with Check again.
  {
    st.pending = true; st.modules = fresh().slice(2); st.run = null; st.user = ADMIN; st.checkedAt = Date.now()
    const page = await browser.open()
    await page.send('Emulation.setDeviceMetricsOverride', { width: 1366, height: 768, deviceScaleFactor: 1, mobile: false })
    await page.go(base + '/')
    await page.until(`document.querySelectorAll('.pu-row').length === 1`, 15000, 'the step')
    expect('the step says when the server last looked, with Check again', /Last looked /.test(await text(page)) && await page.eval(`[...document.querySelectorAll('[data-last-looked] button')].some((b) => b.textContent.trim() === 'Check again')`))
    await clickIn(page, 'wittykaraoke', 'Keep it off for now')
    await page.until(`!!document.querySelector('[data-module=wittykaraoke][data-kept-off]')`, 15000, 'kept off')
    st.onCheck = () => { st.modules = [{ ...fresh()[2], situation: 'needs-update', offer: '0.9.0' }] }
    const checks = st.checks, finished = st.finished
    await click(page, 'Continue')
    await page.until(`[...document.querySelectorAll('.pu-row button')].some((b) => b.textContent.trim() === 'Update')`, 15000, 'Update before finishing')
    expect('Continue looks at the catalogue once more first', st.checks === checks + 1)
    expect('and a version it finds keeps the step, with Update, without finishing', st.finished === finished && st.pending)
    page.close()
    st.pending = false; st.onCheck = null
  }
  // ---- Later a version for this server is out: the banner offers it, and Update installs it.
  {
    st.modules = [{ ...fresh()[2], situation: 'needs-update', offer: '0.9.0' }]; st.run = null
    const installs = st.installs.length
    const page = await browser.open()
    await page.send('Emulation.setDeviceMetricsOverride', { width: 1366, height: 768, deviceScaleFactor: 1, mobile: false })
    await page.go(base + '/settings/libraries')
    await page.until(`document.querySelector('[data-module-choice-banner]')`, 15000, 'the banner for the update')
    expect('the banner says the kept-off module needs a choice again', /1 module needs your choice/.test(await text(page)))
    await click(page, 'Choose')
    await page.until(`document.querySelectorAll('.pu-row').length === 1`, 15000, 'its row')
    expect('it offers Update, and no Keep it off', /0\.9\.0 is ready for this one/.test(await text(page)) && !/Keep it off/.test(await text(page)))
    expect('Update', await clickIn(page, 'wittykaraoke', 'Update'))
    await page.until(`/All your modules are ready/.test((document.body?.innerText || ''))`, 15000, 'updated')
    expect('Update went through the store', st.installs.length === installs + 1 && st.installs.at(-1) === 'wittykaraoke')
    page.close()
  }
  // ---- Everyone else: the waiting page, which carries on by itself.
  {
    st.pending = true; st.modules = fresh(); st.user = SAM
    const page = await browser.open()
    await page.send('Emulation.setDeviceMetricsOverride', { width: 1366, height: 768, deviceScaleFactor: 1, mobile: false })
    await page.go(base + '/library/1')
    await page.until(`/An admin needs to finish setting it up/.test((document.body?.innerText || ''))`, 15000, 'the waiting page')
    await shot(page, '3-waiting')
    expect('someone else sees the waiting page', /Riverside Media was just updated/.test(await text(page)))
    expect('with no way past it but checking again or signing out', (await page.eval(`[...document.querySelectorAll('[data-standalone-card] button, [data-standalone-card] a')].map((b) => b.textContent.trim()).join('|')`)) === 'Check again|Sign in as someone else')
    // Check again while setup still waits: it stays.
    await page.eval(`[...document.querySelectorAll('[data-standalone-card] button')].find((b) => b.textContent.trim() === 'Check again').click()`)
    await new Promise((d) => setTimeout(d, 1500))
    expect('Check again while an admin is still at it stays on the waiting page', /An admin needs to finish setting it up/.test(await text(page)))
    st.pending = false
    await page.until(`!/An admin needs to finish setting it up/.test((document.body?.innerText || ''))`, 25000, 'carrying on')
    expect('it carries on by itself once setup is finished, where the person was', await page.eval('location.pathname') === '/library/1')
    page.close()
  }
  // ---- Check again, once setup is finished, carries on at once rather than at the next 15-second look.
  {
    st.pending = true; st.user = SAM
    const page = await browser.open()
    await page.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 720, deviceScaleFactor: 1, mobile: false })
    await page.go(base + '/library/1')
    await page.until(`/An admin needs to finish setting it up/.test((document.body?.innerText || ''))`, 15000, 'the waiting page again')
    st.pending = false
    // "At once" is the press asking the server there and then, not at the page's next 15-second look. Carrying on is
    // a reload of the app, which a slow machine (CI's browser draws without a graphics chip) can take a while over.
    const asked = st.asked
    await page.eval(`[...document.querySelectorAll('[data-standalone-card] button')].find((b) => b.textContent.trim() === 'Check again').click()`)
    for (let i = 0; i < 30 && st.asked === asked; i++) await new Promise((d) => setTimeout(d, 100))
    expect('Check again asks the server at once', st.asked > asked)
    await page.until(`!/An admin needs to finish setting it up/.test((document.body?.innerText || ''))`, 25000, 'carrying on').then(() => true, () => false).then((ok) => expect('and carries on once setup is finished', ok))
    page.close()
  }
  // ---- First-time setup's Modules step is at /setup/modules too: the wizard draws it there, not the post-update page
  // (#1009: the post-update page came first, and the wizard's Modules step couldn't be reached).
  {
    st.pending = false; st.onboarding = true; st.modules = []; st.user = ADMIN; st.run = null
    const page = await browser.open()
    await page.send('Emulation.setDeviceMetricsOverride', { width: 1366, height: 768, deviceScaleFactor: 1, mobile: false })
    await page.go(base + '/setup/modules')
    await page.until(`/Modules/.test(document.querySelector('.oobe-steps [aria-current=step]')?.textContent || '')`, 15000, "first-time setup's Modules step")
    await shot(page, '5-first-time-modules')
    expect("first-time setup's Modules step opens at /setup/modules", (await page.eval('location.pathname')) === '/setup/modules')
    expect('it is the wizard, not the post-update page', !(await page.eval(`!!document.querySelector('.pu-card')`)) && !/Modules that need your choice/.test(await text(page)))
    page.close()
    st.onboarding = false
  }
  // ---- After setup, a module that breaks later: a banner for admins only, opening the Modules step on its own.
  {
    st.pending = false; st.modules = fresh().slice(1, 2); st.user = ADMIN; st.run = null
    const finishedBefore = st.finished
    const page = await browser.open()
    await page.send('Emulation.setDeviceMetricsOverride', { width: 1366, height: 768, deviceScaleFactor: 1, mobile: false })
    await page.go(base + '/settings/libraries')
    await page.until(`document.querySelector('[data-module-choice-banner]')`, 15000, 'the banner')
    await shot(page, '4-banner')
    expect('an admin sees "1 module needs your choice"', /1 module needs your choice/.test(await text(page)))
    expect('nobody is locked out', !/was just updated/.test(await text(page)))
    await click(page, 'Choose')
    await page.until(`location.pathname === '/setup/modules' && document.querySelectorAll('.pu-row').length === 1`, 15000, '/setup/modules')
    expect('Choose opens the Modules step on its own', /Modules that need your choice/.test(await text(page)) && !/Step 1 of/.test(await text(page)))
    await clickIn(page, 'wittyphotos', 'Switch to 0.9.1')
    await page.until(`/All your modules are ready/.test((document.body ? document.body.innerText : ''))`, 15000, 'switched')
    await page.until(`location.pathname === '/'`, 15000, 'back home')
    expect('it goes back by itself, without finishing anything on the server', st.finished === finishedBefore)
    page.close()
  }
  {
    st.modules = fresh().slice(0, 1); st.user = SAM
    const page = await browser.open()
    await page.go(base + '/settings/libraries')
    await new Promise((d) => setTimeout(d, 2500))
    expect('someone else sees no banner', !(await page.eval(`!!document.querySelector('[data-module-choice-banner]')`)))
    page.close()
  }
} catch (e) {
  expect('the walk', false, e.message)
} finally {
  browser.close()
  server.close()
}
for (const r of results) console.log(r)
console.log(`${results.filter((r) => r.startsWith('ok')).length} ok, ${results.filter((r) => r.startsWith('FAIL')).length} failed`)
