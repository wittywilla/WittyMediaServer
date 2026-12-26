// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The web app as people use it: the real server program (which carries the app inside it), with an empty data folder on
// a free port of this computer, and a headless, muted browser that presses and types. No media but silence made here, no outside network.
// The tests share one server and go in order, as setting a server up does; a parity row names the test that proves it.
//
//   npm run build:app && cargo build -p wms-server && node scripts/test-app.mjs [--server <program>] [--app <folder>] [--only <words, or a pattern of them>] [--shots <folder>]
import { spawn } from 'node:child_process'
import { createHmac } from 'node:crypto'
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, truncateSync, writeFileSync } from 'node:fs'
import { createServer as createHttp, request } from 'node:http'
import { createServer } from 'node:net'
import { tmpdir } from 'node:os'
import { dirname, extname, join, resolve, sep } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { fileURLToPath } from 'node:url'
import { CHECK } from './bidi-check.mjs'
import { launch } from './cdp.mjs'
import { openStore, pack } from './made-store.mjs'

const args = process.argv.slice(2)
const option = (name) => { const i = args.indexOf(name); return i < 0 ? undefined : args[i + 1] }
const exe = process.platform === 'win32' ? '.exe' : ''
const target = process.env.CARGO_TARGET_DIR || join(dirname(fileURLToPath(import.meta.url)), '..', '..', 'target')
const program = option('--server') || [join(target, 'debug', 'wittymediaserver' + exe), join(target, 'release', 'wittymediaserver' + exe)].find(existsSync)
if (!program) { console.error('No server program: cargo build -p wms-server, or --server <program>.'); process.exit(2) }

// Made here for this run, for accounts of a server that is thrown away.
const word = () => 'pw-' + Math.random().toString(36).slice(2) + Math.random().toString(36).slice(2)
const adminWord = word(), adultWord = word(), kidWord = word()
let ownWord = adminWord

const freePort = () => new Promise((ok) => { const s = createServer(); s.listen(0, '127.0.0.1', () => { const { port } = s.address(); s.close(() => ok(port)) }) })
const data = mkdtempSync(join(tmpdir(), 'witty-app-'))
const port = await freePort()
if (port === 9797) throw new Error('never the port a real server uses')
let base = `http://127.0.0.1:${port}`
let said = ''
const server = spawn(program, ['--data', data, '--listen', `127.0.0.1:${port}`, '--open-browser=false'], {
  stdio: ['ignore', 'pipe', 'pipe'],
  // Whatever it would ask of the outside goes to a port of this computer where nothing answers.
  env: { ...process.env, HTTPS_PROXY: 'http://127.0.0.1:9', HTTP_PROXY: 'http://127.0.0.1:9', ALL_PROXY: '', NO_PROXY: '127.0.0.1,localhost' },
})
server.stdout.on('data', (d) => { said += d }); server.stderr.on('data', (d) => { said += d })
const stop = () => { try { server.kill() } catch { /* gone */ } }
process.once('exit', () => { stop(); try { rmSync(data, { recursive: true, force: true }) } catch { /* held */ } })
for (let i = 0; ; i++) {
  if (await fetch(base + "/").then(() => true, () => false)) break
  if (i > 150 || server.exitCode !== null) { console.error('The server did not start:\n' + said.slice(-3000)); process.exit(1) }
  await new Promise((d) => setTimeout(d, 200))
}

// --app <folder>: that build of the app (npm run build:app makes dist-app) in place of the one inside the server, so a
// change to it is tried without building the server again. Everything under /api still goes to the real server.
const app = option('--app') && resolve(option('--app'))
if (app) {
  const KINDS = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.wasm': 'application/wasm', '.woff2': 'font/woff2', '.svg': 'image/svg+xml', '.webmanifest': 'application/manifest+json' }
  const front = createHttp((req, res) => {
    const path = decodeURIComponent(new URL(req.url, 'http://x').pathname)
    if (path.startsWith('/api/')) {
      const on = request({ host: '127.0.0.1', port, path: req.url, method: req.method, headers: req.headers }, (r) => { res.writeHead(r.statusCode, r.headers); r.pipe(res) })
      on.on('error', () => res.destroy())
      res.on('close', () => on.destroy())
      req.pipe(on)
      return
    }
    const file = join(app, path)
    // As the server has them: a file, or only its gzipped copy; any other address is the app's own page.
    const held = [file, join(app, 'index.html')].filter((f) => f.startsWith(app + sep)).flatMap((f) => [[f, f], [f, f + '.gz']]).find(([, f]) => existsSync(f) && statSync(f).isFile())
    if (!held) { res.writeHead(404); res.end(); return }
    res.writeHead(200, { 'Content-Type': KINDS[extname(held[0])] || 'application/octet-stream', ...(held[1].endsWith('.gz') ? { 'Content-Encoding': 'gzip' } : {}) })
    res.end(readFileSync(held[1]))
  })
  await new Promise((d) => front.listen(0, '127.0.0.1', d))
  base = `http://127.0.0.1:${front.address().port}`
}

// ---------------------------------------------------------------- a person at the page

// Put in every page: finds things as a person or a screen reader would, by their words, in the dialog on top if there is one.
const EYES = `window.see = (() => {
  const shown = (e) => !!e.getClientRects().length && getComputedStyle(e).visibility !== 'hidden'
  const top = () => [...document.querySelectorAll('[role=dialog], [role=alertdialog]')].filter(shown).pop() || document.body
  const said = (e) => (e.getAttribute('aria-label') || e.textContent || '').replace(/[\\u2066-\\u2069]/g, '').replace(/\\s+/g, ' ').trim()
  const fits = (s, words) => s === words || s.startsWith(words + ' (required)')
  return {
    text: () => (top().innerText || '').replace(/[\\u2066-\\u2069]/g, '').replace(/\\s+/g, ' '),
    // Whatever case the styles draw it in.
    has: (words) => (top().innerText || '').replace(/\\s+/g, ' ').toLowerCase().includes(words.toLowerCase()),
    toast: (words) => [...document.querySelectorAll('.toast-text')].some((e) => e.innerText.replace(/[\\u2066-\\u2069]/g, '').replace(/\\s+/g, ' ').includes(words)),
    // By its whole name first, else by one line of what it shows (a tick's title, a profile's name under its picture).
    button: (words) => {
      const all = [...top().querySelectorAll('button, a, [role=switch], [role=checkbox]')].filter(shown)
      return all.find((e) => fits(said(e), words)) || all.find((e) => !e.hasAttribute('aria-label') && [...e.querySelectorAll('*')].some((x) => !x.children.length && x.textContent.trim() === words))
    },
    buttons: () => [...top().querySelectorAll('button, a, [role=switch], [role=checkbox]')].filter(shown).map(said),
    field: (words) => [...top().querySelectorAll('input, textarea, select')].filter(shown).find((e) => fits(e.getAttribute('aria-label') || '', words) || (e.getAttribute('aria-labelledby') || '').split(' ').some((id) => fits(document.getElementById(id)?.textContent.trim() || '', words)) || [...(e.labels || [])].some((l) => fits(l.textContent.replace(/\\s+/g, ' ').trim(), words))),
    wrong: () => [...top().querySelectorAll('.ui-field-error, .error')].filter(shown).map((e) => e.textContent.trim()),
  }
})()`

const browsers = []
async function person() {
  // GitHub's own runners don't let Chrome make its sandbox, and have no graphics card.
  const theirs = process.env.RUNNER_ENVIRONMENT === 'github-hosted'
  const browser = await launch({ width: 1280, height: 900, software: !!process.env.CI, startMs: 90000, args: ['--lang=en', '--host-resolver-rules=MAP witty.test 127.0.0.1', ...(theirs ? ['--no-sandbox'] : [])] })
  browsers.push(browser)
  const page = await browser.open()
  await page.send('Page.addScriptToEvaluateOnNewDocument', { source: EYES })
  const q = JSON.stringify
  const me = {
    page,
    go: async (path) => { await page.go(base + path) },
    see: (words, ms) => page.until(`window.see?.has(${q(words)})`, ms, `“${words}”`),
    gone: (words, ms) => page.until(`!window.see?.has(${q(words)})`, ms, `“${words}” to go`),
    told: (words, ms) => page.until(`window.see?.toast(${q(words)})`, ms, `the note “${words}”`),
    has: (words) => page.eval(`window.see.has(${q(words)})`),
    buttons: () => page.eval('window.see.buttons()'),
    offers: (words) => page.eval(`!!window.see.button(${q(words)})`),
    wrong: () => page.eval('window.see.wrong()'),
    async press(words, tries = 3) {
      await page.until(`(() => { const b = window.see?.button(${q(words)}); return b && !b.disabled && b.getAttribute('aria-busy') !== 'true' })()`, 40000, `the button “${words}”`)
      // Where it is once it has stopped moving (a step sliding in) and nothing is over it.
      const at = await page.eval(`(async () => {
        const frame = () => new Promise((d) => requestAnimationFrame(d))
        let was = '', why = 'it was never there'
        for (let i = 0; i < 180; i++) {
          const b = window.see.button(${q(words)})
          if (b) {
            if (!was) b.scrollIntoView({ block: 'center', behavior: 'instant' })
            const r = b.getBoundingClientRect(), x = r.x + r.width / 2, y = r.y + r.height / 2, now = [x, y].join()
            const hit = document.elementFromPoint(x, y)
            const free = hit && (b.contains(hit) || hit.contains(b))
            why = now !== was ? 'it kept moving' : hit ? 'over it: ' + (hit.className || hit.tagName) : 'it is outside the window, at ' + now + ' of ' + innerWidth + 'x' + innerHeight
            // The page grew after it was brought into view (a step that came in late), and it now stands still out of sight: brought in again.
            if (now === was && !free) { b.scrollIntoView({ block: 'center', behavior: 'instant' }); was = ''; await frame(); continue }
            if (now === was && free) {
              window.pressed = false
              const heard = (e) => { if (b.contains(e.target)) window.pressed = true }
              document.addEventListener('click', heard, { capture: true, once: true })
              return { x, y }
            }
            was = now
          }
          await frame(); await frame()
        }
        return { why }
      })()`)
      if (at.why) throw new Error(`the button “${words}” never stood still with nothing over it (${at.why})`)
      for (const type of ['mousePressed', 'mouseReleased']) await page.send('Input.dispatchMouseEvent', { type, ...at, button: 'left', clickCount: 1 })
      // Something that came in late may have moved it from under the pointer: a person would press again.
      if (await page.eval('window.pressed === false').catch(() => false)) {
        if (!tries) throw new Error(`the button “${words}” was never under the pointer`)
        await me.press(words, tries - 1)
      }
    },
    // The server slows down whoever has just been wrong, and says for how long: then it is pressed again.
    async tryAt(words) {
      for (let i = 0; i < 8; i++) {
        await me.press(words)
        await new Promise((d) => setTimeout(d, 700))
        if (!await me.has('Too many tries')) return
        await new Promise((d) => setTimeout(d, 2000))
      }
      throw new Error(`“${words}” was slowed down for too long`)
    },
    async type(label, text) {
      await page.until(`window.see?.field(${q(label)})`, 40000, `the field “${label}”`)
      // A dialog or page that is just opening may take the focus in between: then it is typed again. A field may shorten
      // what it is given (a letter in a number), but never keeps what was there or loses all of it.
      for (let i = 0; i < 20; i++) {
        // The page may still be putting the cursor somewhere itself (the first field that is wrong): typed once it stays here.
        const here = await page.eval(`(async () => {
          const f = window.see.field(${q(label)}); f.focus(); f.select?.()
          for (let i = 0; i < 4; i++) await new Promise((d) => requestAnimationFrame(d))
          return document.activeElement === f
        })()`)
        if (!here) continue
        if (text) await page.send('Input.insertText', { text }); else await page.eval(`document.execCommand('delete')`)
        const now = await page.eval(`window.see.field(${q(label)})?.value ?? null`)
        if (now === text || (now && now.length < text.length)) return
        await new Promise((d) => setTimeout(d, 200))
      }
      throw new Error(`“${label}” didn’t take what was typed`)
    },
    async choose(label, value) {
      await page.until(`window.see?.field(${q(label)})`, 40000, `the choice “${label}”`)
      await page.eval(`(() => { const f = window.see.field(${q(label)}); Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set.call(f, ${q(value)}); f.dispatchEvent(new Event('change', { bubbles: true })) })()`)
    },
    field: (label, what) => page.eval(`window.see.field(${q(label)})?.${what}`),
    enter: () => page.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, text: '\r' }).then(() => page.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 })),
    // Signed in as this name: the server knows them, and the app has drawn it.
    is: async (name) => {
      for (const until = Date.now() + 40000; ; await new Promise((d) => setTimeout(d, 150))) {
        if (await page.eval(`fetch('/api/v2/me').then((r) => r.ok ? r.json() : {}).then((x) => x.name === ${q(name)} && !!document.querySelector('.app-framed'))`).catch(() => false)) return
        if (Date.now() > until) throw new Error(`never signed in as ${name}`)
      }
    },
    // The app asks for the password again before anything only its owner should do.
    async confirm(password) { await me.see('Confirm it’s you'); await me.type('Your password', password); await me.tryAt('Confirm'); await me.gone('Confirm it’s you') },
  }
  return me
}

const same = (is, want, what) => { if (JSON.stringify(is) !== JSON.stringify(want)) throw new Error(`${what}: is ${JSON.stringify(is)}, should be ${JSON.stringify(want)}`) }
const ok = (yes, what) => { if (!yes) throw new Error(what) }

// The six digits an authenticator app shows (RFC 6238), `later` steps of thirty seconds from now.
function digits(secret, later = 0) {
  const bits = [...secret.replace(/\s/g, '')].map((c) => 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567'.indexOf(c).toString(2).padStart(5, '0')).join('')
  const key = Buffer.from(bits.match(/.{8}/g).map((b) => parseInt(b, 2)))
  const at = Buffer.alloc(8); at.writeBigUInt64BE(BigInt(Math.floor(Date.now() / 30000) + later))
  const h = createHmac('sha1', key).update(at).digest(), o = h[19] & 15
  return String((h.readUInt32BE(o) & 0x7fffffff) % 1000000).padStart(6, '0')
}

// Confirms with the password when it is asked for, which it isn't for ten minutes after the last time.
async function confirmed(who, done) {
  await who.page.until(`window.see.has('Confirm it’s you') || (${done})`)
  if (await who.has('Confirm it’s you')) await who.confirm(ownWord)
}

// Changes what one address of the server answers this page, from the next page opened. `change` is the body of a function
// of the real answer. What it gives back ends it.
async function pretend(who, path, change) {
  const { identifier } = await who.page.send('Page.addScriptToEvaluateOnNewDocument', { source: `{
    const real = window.fetch
    window.fetch = async (at, ...rest) => {
      const answer = await real(at, ...rest)
      if (new URL(at.url || at, location.href).pathname !== ${JSON.stringify(path)} || !answer.ok) return answer
      const body = await answer.json()
      return new Response(JSON.stringify(((x) => { ${change} })(body)), { headers: { 'Content-Type': 'application/json' } })
    }
  }` })
  return () => who.page.send('Page.removeScriptToEvaluateOnNewDocument', { identifier })
}

const picture = async (who, name) => { if (shots) { mkdirSync(shots, { recursive: true }); writeFileSync(join(shots, name + '.png'), await who.page.shot()) } }

// ---------------------------------------------------------------- the tests, in order

const tests = []
const test = (name, run) => tests.push({ name, run })
const a = await person()

// The step that is open, by its heading: the list of steps beside it names them all.
const onStep = (title) => a.page.until(`document.querySelector('.oobe-card h1')?.textContent === ${JSON.stringify(title)}`, 40000, `the step “${title}”`)

test('setup asks for the language, makes the first account, and says what is wrong beside each field', async () => {
  await a.go('/')
  await a.see('Choose your language')
  await a.press('Deutsch')
  await a.page.until(`document.documentElement.lang === 'de'`, 40000, 'the page in German')
  await a.press('English')
  await a.page.until(`document.documentElement.lang === 'en'`, 40000, 'the page in English again')
  await a.press('Continue')
  await onStep('Let’s set up your server')
  await a.press('Advanced setup')
  await onStep('Language and time')
  await a.press('Continue')
  await onStep('Create your account')
  await a.press('Create account')
  await a.see('Type a name to sign in with.')
  ok((await a.wrong()).some((w) => w.startsWith('Your password needs at least')), 'a short password is not said')
  await a.type('Name to sign in with', 'alex')
  await a.type('Password', adminWord)
  await a.type('Type it again', adminWord + 'x')
  await a.press('Create account')
  await a.see('The two passwords are different. Type it again.')
  await a.type('Type it again', adminWord)
  await a.press('Create account')
  // The data folder is only asked about on a computer with a desktop.
  await a.page.until(`['Where your data is kept', 'Name your server'].includes(document.querySelector('.oobe-card h1')?.textContent)`, 40000, 'the first step after the account')
  if (await a.has('Where your data is kept')) await a.press('Continue')
  await onStep('Name your server')
})

test('setup goes through every step and back, also after loading the page again', async () => {
  await a.press('Continue')
  await onStep('Who will use it?')
  await a.press('Add a person')
  await a.type('Name to sign in with', 'first')
  await a.choose('What kind of account', 'adult')
  await a.type('Password', adultWord)
  await a.press('Add')
  await a.see('first Adult')
  await a.press('Continue')
  await onStep('Add modules')
  await a.press('Continue')
  await onStep('Add your media')
  await a.press('Continue')
  for (const title of ['Bring your things over', 'Posters and details', 'Logos']) { await onStep(title); await a.press('Continue') }
  // Lyrics from online are a question, answered with no until someone says otherwise, and the answer is kept.
  await onStep('Lyrics and karaoke')
  await a.see('Find lyrics online')
  const shown = (on) => a.page.until(`document.querySelector('.su-tick')?.getAttribute('aria-checked') === '${on}'`, 40000, `the tick for lyrics online to be ${on}`)
  const kept = async (on) => {
    for (let i = 0; i < 100; i++) {
      if (await a.page.eval(`fetch('/api/v2/settings').then((r) => r.json()).then((s) => s.lyricsOnline)`) === on) return
      await new Promise((d) => setTimeout(d, 100))
    }
    throw new Error(`lyrics online wasn’t saved as ${on}`)
  }
  await shown(false)
  await kept(false)
  await a.press('Find lyrics online')
  await kept(true)
  await a.go('/')
  await a.see('Karaoke voices')
  await shown(true)
  await picture(a, 'setup-music')
  await a.press('Find lyrics online')
  await kept(false)
  await a.press('Continue')
  for (const title of ['Where to watch', 'Choose a look']) { await onStep(title); await a.press('Continue') }
  await onStep('Your home network')
  await a.see('Phones and TVs can’t reach this server yet.')
  await a.see('The port browsers and apps')
  same(await a.field('Port', 'value'), String(port), 'the port')
  await picture(a, 'setup-network')
  await a.go('/')
  await onStep('Your home network')
  for (const title of ['Your home network', 'Away from home', 'Two-step sign-in']) { await onStep(title); await a.press('Continue') }
  await onStep('You’re all set')
  await a.see('No libraries yet')
  await a.see('2 people')
  await picture(a, 'setup-ready')
  // A step that is done is a way back; the account's is not.
  same(await a.page.eval(`[...document.querySelectorAll('.oobe-steps button')].map((b) => b.querySelector('.oobe-step-label').textContent).filter((l) => l !== 'Data folder')`),
    ['Server name', 'People', 'Modules', 'Media', 'Bring your things over', 'Posters and details', 'Logos', 'Lyrics and karaoke', 'Where to watch', 'Look', 'Network', 'Away from home', 'Two-step sign-in'], 'the steps to go back to')
  const backTo = (label) => a.page.eval(`[...document.querySelectorAll('.oobe-steps button')].find((b) => b.querySelector('.oobe-step-label').textContent === ${JSON.stringify(label)}).click()`)
  await backTo('People')
  await onStep('Who will use it?')
  await picture(a, 'setup-people')
  await a.press('Back')
  await onStep('Name your server')
  for (const title of ['Name your server', 'Who will use it?', 'Add modules', 'Add your media', 'Bring your things over', 'Posters and details', 'Logos', 'Lyrics and karaoke', 'Where to watch', 'Choose a look', 'Your home network', 'Away from home', 'Two-step sign-in']) { await onStep(title); await a.press('Continue') }
  await onStep('You’re all set')
})

test('setup can be finished with no library, for later', async () => {
  await a.press('Finish')
  await a.is('alex')
  await a.go('/settings/people')
  await a.press('Remove first')
  await a.press('Remove')
  await a.told('first removed')
  await a.go('/settings/libraries')
  await a.see('No libraries yet')
  await a.press('Add your first library')
  await a.see('What do you want to add?')
  await a.press('Cancel')
})

// Adding a library is a page of its own: what to add, where it is, and a last look. A kind's button is its name and a line.
const pickKind = (label) => a.page.until(`(() => { const b = [...document.querySelectorAll('.al-kinds button')].find((x) => x.querySelector('b').textContent === ${JSON.stringify(label)}); b?.click(); return !!b })()`, 40000, `the kind “${label}”`)
// Without the folder browsing module, the folder's path is typed.
async function givePath(folder) {
  await a.type('Path on the server', folder)
  await a.press('Use this path')
}
async function add() {
  await a.press('Add library')
  await a.page.until(`window.see.has('Write into your media folders?') || !!window.see.button('Done')`, 40000, 'the library to be added')
  if (await a.has('Write into your media folders?')) await a.press('Don’t write there')
  await a.press('Done')
}
async function addLibrary(name, kind, folder) {
  await a.press('Add a library')
  await pickKind(kind)
  await givePath(folder)
  await a.press('Continue with 1 folder')
  await a.type('Name', name)
  await add()
}

test('a library is added, changed and removed, and removing asks first', async () => {
  await a.go('/settings/libraries')
  await a.press('Add a library')
  await a.see('What do you want to add?')
  await a.press('More kinds')
  const kinds = await a.page.eval(`document.querySelectorAll('.al-kinds li').length`)
  ok(kinds >= 16, `only ${kinds} kinds of library`)
  await pickKind('TV shows')
  await a.type('Path on the server', 'evenings')
  await a.press('Use this path')
  await a.page.until(`!!document.querySelector('.fb-type [role=alert]')`, 40000, 'a half path to be refused')
  await givePath(data)
  await a.press('Continue with 1 folder')
  await a.type('Name', '')
  await a.press('Add library')
  await a.see('Type a name for this library.')
  await a.type('Name', 'Evenings')
  await add()
  await a.see('Evenings')
  await a.see('TV shows')
  await a.press('More for Evenings')
  await a.press('Name and folders…')
  await a.see('A library’s kind can’t be changed.')
  await a.type('Name', 'Late evenings')
  await a.press('Save')
  await a.see('Late evenings')
  await a.press('More for Late evenings')
  await a.press('Remove this library…')
  await a.see('Its files stay where they are.')
  await a.press('Cancel')
  await a.see('Late evenings')
  await a.press('More for Late evenings')
  await a.press('Remove this library…')
  await a.press('Remove')
  await a.see('No libraries yet')
  ok(existsSync(data), 'the folder went with the library')
})

test('without folder browsing, a library’s folder is typed, and can be taken out again', async () => {
  await a.go('/settings/libraries')
  await a.press('Add a library')
  await pickKind('Movies')
  await a.see('Type the folder’s path on the server’s computer.')
  await givePath(data)
  await a.page.until(`!!window.see.button('Continue with 1 folder')`, 40000, 'the folder to be taken')
  await a.press(`Take ${data} out`)
  await a.gone('Continue with 1 folder')
})

test('an administrator reads the legal notice once', async () => {
  await a.go('/settings')
  await a.see('Things to finish')
  await a.press('Show')
  await a.see('Before you share this server')
  await a.press("I've read this")
  await a.gone('Before you share this server')
  await a.go('/settings/general')
  await a.see('Parents’ PIN')
  await new Promise((d) => setTimeout(d, 500))
  ok(!await a.has('Things to finish'), 'the notice came back')
})

test('people are added, each with what their kind needs', async () => {
  await a.go('/settings/people')
  await a.press('Add a person')
  await a.press('Add')
  await a.see('Type a name to sign in with.')
  await a.type('Name to sign in with', 'robin')
  await a.press('No password')
  await a.press('Add')
  await a.told('robin added')
  await a.press('Done')
  await a.see('robin Kids')
  await a.see('Tap to sign in')
  await a.press('Add a person')
  await a.type('Name to sign in with', 'sam')
  await a.choose('What kind of account', 'adult')
  ok(!await a.offers('No password'), 'an adult can be made with no password')
  await a.type('Password', 'short')
  await a.press('Add')
  ok((await a.wrong()).some((w) => w.startsWith('The password needs at least')), 'a short password is not said')
  await a.type('Password', adultWord)
  await a.press('Add')
  await a.told('sam added')
  await a.press('Done')
  await a.see('sam Adult')
})

test('a profile’s name is changed, and nothing about yourself can be removed', async () => {
  await a.press('Edit robin')
  same([await a.field('Name to sign in with', 'maxLength'), await a.field('Name people see', 'maxLength')], [40, 60], 'the longest names the server takes')
  await a.type('Name to sign in with', '')
  await a.press('Save')
  await a.see('Type a name to sign in with.')
  await a.type('Name to sign in with', 'robin')
  await a.type('Name people see', 'Robin R')
  await a.press('Save')
  await a.see('Robin R Kids')
  await a.see('Signs in as robin')
  const all = await a.buttons()
  ok(all.includes('Edit alex') && all.includes('Remove Robin R') && all.includes('Limits for Robin R'), `the buttons are ${all.join(', ')}`)
  ok(!all.includes('Remove alex') && !all.includes('New password for alex') && !all.includes('Limits for alex'), 'something is offered that shouldn’t be')
})

test('a password is given to someone, and taken away again', async () => {
  await a.press('New password for Robin R')
  await a.type('New password', kidWord)
  await a.type('Type it again', kidWord + '1')
  await a.press('Change password')
  await a.see('The two passwords are different.')
  await a.type('Type it again', kidWord)
  await a.press('Change password')
  await a.told('New password saved for Robin R')
  await a.go('/settings/people')
  await a.press('Take Robin R’s password away')
  await a.press('Take it away')
  await a.told('Robin R signs in with a tap now')
  await a.see('Tap to sign in')
})

test('a profile’s limits are saved, or left alone with Cancel', async () => {
  // A kids' account starts out limited.
  const limited = () => a.page.eval(`window.see.button('Limit by age rating').getAttribute('aria-checked')`)
  await a.press('Limits for Robin R')
  await a.see('Highest age rating')
  const first = await limited()
  await a.press('Limit by age rating')
  await a.press('Cancel')
  await a.press('Limits for Robin R')
  await a.see('Limit by age rating')
  same(await limited(), first, 'the limit after Cancel')
  if (first !== 'true') await a.press('Limit by age rating')
  await a.choose('Highest age rating', '9')
  await a.press('Save limits')
  await a.told('Limits saved')
  await a.press('Limits for Robin R')
  await a.see('Highest age rating')
  same([await limited(), await a.field('Highest age rating', 'value')], ['true', '9'], 'the limit kept')
  await a.press('Cancel')
})

test('a kid’s screen time today is shown, and more is given', async () => {
  await a.press('More time today for Robin R')
  await a.see('Used today')
  await a.press('30 more minutes')
  await a.told('Robin R has 30 more minutes today')
  await a.see('Extra time given today')
  await a.press('Close')
})

test('a wrong password says so, and a code or Someone else goes back to the profiles', async () => {
  await a.go('/sign-out')
  await a.see('Who’s watching?')
  ok(await a.offers('Sign in with another account'), 'no way to another account')
  await a.press('Other ways to sign in')
  ok(await a.offers('Sign in with your phone'), 'the ways to sign in are missing')
  await a.press('sam')
  // The cursor is in the password, and stays there: the heading takes the focus only where there is nothing to type in.
  await a.page.until(`!!window.see.field('Password')`, 40000, 'the password')
  await new Promise((d) => setTimeout(d, 400))
  same(await a.page.eval(`document.activeElement === window.see.field('Password')`), true, 'the cursor is in the password')
  await a.type('Password', 'not-it-at-all')
  await a.enter()
  await a.see('That password isn’t right. Try again.')
  await a.press('Someone else')
  await a.see('Who’s watching?')
  await a.press('Sign in with another account')
  await a.tryAt('Sign in')
  await a.see('Type a name to sign in with.')
  await a.type('Name to sign in with', 'sam')
  await a.type('Password', adultWord)
  await a.enter()
  await a.is('sam')
  // Signed out from the address that does it, and still signed in after the page is loaded again.
  same(await a.page.eval('location.pathname'), '/', 'the address after signing in again')
})

test('an adult sees the kids’ accounts and their own, and not the server’s pages', async () => {
  await a.go('/settings/people')
  await a.see('Robin R')
  ok(!await a.has('alex'), 'an adult sees the administrator')
  ok(!await a.offers('General') && !await a.offers('Libraries'), 'an adult is offered the server’s settings')
  await a.press('Add a child')
  same(await a.field('What kind of account', 'options.length'), 1, 'the kinds an adult can add')
  await a.press('Cancel')
  await a.go('/settings/libraries')
  await a.page.until(`location.pathname !== '/settings/libraries'`, 40000, 'the page to give way')
})

test('a kid signs in with a tap, and is offered only their own account', async () => {
  await a.go('/sign-out')
  await a.press('Robin R')
  await a.is('robin')
  await a.go('/settings/account')
  await a.see('Ask whoever looks after your account to change your password.')
  ok(!await a.offers('People') && !await a.offers('General'), 'a kid is offered more than their own account')
  ok(!await a.has('Approve a device') && !await a.has('Two-step sign-in'), 'a kid is offered what only an adult has')
})

test('two-step sign-in is turned on, asked for, and turned off', async () => {
  await a.go('/sign-out')
  await a.press('alex')
  await a.type('Password', ownWord)
  await a.tryAt('Sign in')
  await a.is('alex')
  await a.go('/settings/account')
  await a.press('Turn on')
  await a.confirm(ownWord)
  await a.see('Scan this with an authenticator app')
  const secret = await a.page.eval(`document.querySelector('.app-secret').textContent`)
  await a.type('Code', '000000')
  await a.press('Turn on')
  await a.see('That code isn’t right, or it has been used already.')
  await a.type('Code', digits(secret))
  await a.press('Turn on')
  await a.see('Save these recovery codes')
  const spare = await a.page.eval(`document.querySelector('.app-codes code').textContent`)
  await a.press('I’ve saved them')
  await a.see('recovery codes left')
  await a.go('/sign-out')
  await a.press('alex')
  await a.type('Password', ownWord)
  await a.tryAt('Sign in')
  await a.type('Code', '000000')
  await a.tryAt('Sign in')
  await a.see('That code isn’t right, or it has been used already.')
  ok(await a.field('Code', 'isConnected') && await a.offers('Back'), 'a wrong code closed the step')
  await a.type('Code', spare)
  await a.tryAt('Sign in')
  await a.is('alex')
  await a.go('/settings/account')
  await a.see('recovery codes left')
  await a.press('Turn off')
  await a.press('Turn it off')
  await a.see('Confirm it’s you')
  await a.type('Your password', ownWord)
  await a.type('Code', digits(secret, 1))
  await a.press('Confirm')
  await a.told('Two-step sign-in is off')
  await a.see('Recommended for administrators.')
})

let b
test('a device shows a code, and is let in from one that is signed in', async () => {
  b = await person()
  await b.go('/')
  await b.press('Other ways to sign in')
  await b.press('Sign in with your phone')
  await b.see('The code works until')
  const code = await b.page.eval(`document.querySelector('.app-code [role=img]').getAttribute('aria-label').replace(/^.*: /, '').replace(/ /g, '')`)
  await a.go('/settings/account')
  await a.press('Find the device')
  await a.see('Type the code the device is showing.')
  await a.type('Code', 'ZZZZZZZZ'.slice(0, code.length))
  await a.press('Find the device')
  await a.see('No device is showing that code.')
  await a.type('Code', code)
  await a.tryAt('Find the device')
  await a.see('Is this the device?')
  // The device shows a PIN beside its code, which approving asks for.
  await a.type('PIN', await b.page.eval(`[...document.querySelectorAll('.app-code')][1].querySelector('.spec-code-chars').textContent`))
  await a.tryAt('Approve')
  await a.see('is signed in as alex')
  await b.gone('The code works until', 20000)
  await b.go('/settings/account')
  await b.see('Your account')
})

test('every other device is signed out at once, after asking', async () => {
  await a.go('/settings/account')
  await a.press('Sign out the others')
  await a.see('Sign out everywhere else?')
  await a.press('Sign them out')
  await a.told('Your other devices are signed out')
  await a.page.until(`!window.see.button('Sign out the others')`, 40000, 'the button to go with the last other device')
  await b.go('/settings/account')
  await b.see('Who’s watching?')
})

test('your own password is changed, with the old one asked for', async () => {
  await a.go('/settings/account')
  const next = word()
  await a.type('Current password', 'not-it-at-all')
  await a.type('New password', next)
  await a.type('Type it again', next)
  await a.press('Change password')
  await a.see('That isn’t your current password. Try again.')
  await a.type('Current password', ownWord)
  await a.tryAt('Change password')
  await a.told('Password changed; other devices are signed out')
  ownWord = next
})

test('an administrator is removed only with your own password again', async () => {
  await a.go('/settings/people')
  await a.press('Add a person')
  await a.type('Name to sign in with', 'jo')
  await a.choose('What kind of account', 'admin')
  await a.type('Password', word())
  await a.press('Add')
  await a.page.until(`window.see.has('Confirm it’s you') || window.see.toast('jo added')`)
  if (await a.has('Confirm it’s you')) await a.confirm(ownWord)
  await a.told('jo added')
  await a.press('Done')
  // Signed in afresh, so that nothing confirmed a moment ago still counts.
  await a.go('/sign-out')
  await a.press('alex')
  await a.type('Password', ownWord)
  await a.tryAt('Sign in')
  await a.is('alex')
  await a.go('/settings/people')
  await a.press('Remove jo')
  await a.press('Remove')
  await a.confirm(ownWord)
  await a.told('jo removed')
  await a.gone('jo Administrator')
})

test('the app’s language is chosen for this device, and kept', async () => {
  // The globe opens the list of languages, each under its own name.
  const choose = async (code) => {
    await a.page.until(`!!document.querySelector('.app-framed .lang-globe')`, 40000, 'the globe')
    await a.page.eval(`document.querySelector('.app-framed .lang-globe').click()`)
    await a.page.until(`(() => { const b = [...document.querySelectorAll('.lang-choice')].find((x) => x.querySelector('.lang-own').lang === ${JSON.stringify(code)}); b?.click(); return !!b })()`, 40000, `the language “${code}”`)
  }
  await a.go('/settings/language')
  await a.see('Movies, shows and their details keep their own languages.')
  await a.page.eval(`document.querySelector('.app-framed .lang-globe').click()`)
  await a.page.until(`document.querySelectorAll('.lang-choice').length > 20`, 40000, 'the languages')
  await a.go('/settings/language')
  await choose('ar')
  await a.page.until(`document.documentElement.dir === 'rtl'`, 40000, 'the page to run from right to left')
  await a.go('/settings/language')
  await a.page.until(`document.documentElement.lang === 'ar'`, 40000, 'the language to be kept')
  await choose('en')
  await a.see('Movies, shows and their details keep their own languages.')
})

test('the open-source licenses are listed, found and read', async () => {
  await a.go('/settings/licenses')
  await a.see('It’s built with')
  await a.type('Find a component or license', 'zzqqxx')
  await a.see('Nothing here matches.')
  await a.type('Find a component or license', 'mit')
  await a.page.until(`document.querySelectorAll('.lic-row').length > 3`)
  const name = await a.page.eval(`[...document.querySelectorAll('.lic-row')].find((r) => r.querySelector('button')).querySelector('.lic-name bdi').textContent`)
  await a.press('Read license: ' + name)
  await a.page.until(`document.querySelector('.lic-text')?.textContent.length > 200`, 40000, 'the text of a license')
  await a.press('Hide license: ' + name)
  await a.page.until(`!document.querySelector('.lic-text')`)
})

test('the formats this server knows are listed and found', async () => {
  await a.go('/settings/formats')
  await a.see('Codecs the server knows by name')
  const all = await a.page.eval(`document.querySelectorAll('.formats-row').length`)
  ok(all > 40, `only ${all} rows`)
  await a.type('Find a format or extension', '.flac')
  await a.page.until(`document.querySelectorAll('.formats-row').length < 6 && window.see.has('.flac')`)
  await a.type('Find a format or extension', 'zzqqxx')
  await a.see('Nothing here matches “zzqqxx”.')
})

test('video quality is chosen for the account and for this device, and kept', async () => {
  await a.go('/settings/quality')
  await a.choose('Video quality at home', '720p')
  await a.told('Saved')
  await a.choose('Video quality on this device away from home', '480p')
  await a.go('/settings/quality')
  await a.see('Away from home, for everyone')
  const chosen = async () => [await a.field('Video quality at home', 'value'), await a.field('Video quality away from home', 'value'), await a.field('Video quality on this device at home', 'value'), await a.field('Video quality on this device away from home', 'value')]
  same(await chosen(), ['720p', 'auto', 'auto', '480p'], 'the choices kept')
  // What another app chose stays, and is shown.
  await a.page.eval(`fetch('/api/v2/me/streaming', { method: 'PUT', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ home: { mode: 'limits', maxHeight: 576 } }) }).then((r) => r.ok)`)
  await a.go('/settings/quality')
  await a.see('up to 576p (set in another app)')
  await a.choose('Video quality at home', 'auto')
  await a.told('Saved')
})

test('a kid whose screen time is over is told why, and a parent’s PIN gives more', async () => {
  const call = (method, path, body) => a.page.eval(`fetch('/api/v2${path}', { method: ${JSON.stringify(method)}, headers: { 'Content-Type': 'application/json' }, body: ${JSON.stringify(JSON.stringify(body))} }).then(async (r) => ({ ok: r.ok, ...await r.json().catch(() => ({})) }))`)
  await a.go('/settings/general')
  await a.press('Set a PIN')
  await a.type('PIN', '4821')
  await a.type('The same PIN again', '4821')
  await a.press('Save')
  await a.page.until(`window.see.has('Confirm it’s you') || window.see.toast('The parents’ PIN is set')`)
  if (await a.has('Confirm it’s you')) await a.confirm(ownWord)
  await a.told('The parents’ PIN is set')
  // Not before a minute to midnight, which is all day; the second has a few minutes that a parent gave.
  for (const [name, minutes] of [['toni', 0], ['lee', 8]]) {
    const { id } = await call('POST', '/accounts', { name, role: 'kids' })
    ok(id, `${name} wasn’t added`)
    ok((await call('PUT', `/accounts/${id}/limits`, { time: { from: '23:59' } })).ok, 'the time rules weren’t saved')
    if (minutes) ok((await call('POST', `/accounts/${id}/screen-time/extra`, { minutes })).ok, 'no extra time')
  }
  const c = await person()
  await c.go('/')
  await c.press('toni')
  await c.see('It’s a bit early')
  await c.see('You can watch again at')
  await c.press('OK')
  await c.gone('It’s a bit early')
  await c.go('/')
  await c.press('Ask a grown-up')
  await c.press('Give more time')
  await c.see('The PIN is four to twelve digits.')
  await c.type('The parents’ PIN', '0000')
  await c.tryAt('Give more time')
  await c.see('That isn’t the parents’ PIN. Try again.')
  if (shots) { mkdirSync(shots, { recursive: true }); writeFileSync(join(shots, 'ask-a-parent.png'), await c.page.shot()) }
  await c.type('The parents’ PIN', '4821')
  await c.tryAt('Give more time')
  await c.gone('Ask a grown-up')
  await c.go('/')
  await c.is('toni')
  ok(!await c.has('It’s a bit early'), 'told again after more time was given')
  // Its own limits, changed there by a parent.
  await c.go('/settings/account')
  await c.see('Your limits')
  await c.press('Change, with a parent')
  if (await c.page.eval(`window.see.button('Limit by age rating').getAttribute('aria-checked')`) !== 'true') await c.press('Limit by age rating')
  await c.choose('Highest age rating', '6')
  await c.press('Save limits')
  await c.see('The PIN is four to twelve digits.')
  await c.type('The parents’ PIN', '4821')
  if (shots) writeFileSync(join(shots, 'own-limits.png'), await c.page.shot())
  await c.tryAt('Save limits')
  await c.told('Limits saved')
  await c.see('Highest age rating 6')
  const d = await person()
  await d.go('/')
  await d.tryAt('lee')
  await d.see('minutes of screen time left')
})

test('the settings of the server name what it is', async () => {
  await a.go('/settings/about')
  await a.see('Version')
  ok(/\d+\.\d+/.test(await a.page.eval('window.see.text()')), 'no version is shown')
})

test('the guides are found, read and searched, signed in or not', async () => {
  await a.go('/help')
  await a.see('Everything about this server, built in.')
  await a.press('Troubleshooting')
  await a.see('On this page')
  same(await a.page.eval(`document.querySelector('.help-side-link.active')?.textContent`), 'Troubleshooting', 'the guide marked in the list')
  const parts = await a.page.eval(`(() => { const d = document.querySelector('.help-toc'); return { open: d.open, n: d.querySelectorAll('a').length } })()`)
  ok(parts.n >= 3 && parts.open === (parts.n <= 12), `the contents: ${JSON.stringify(parts)}`)
  if (!parts.open) await a.page.eval(`document.querySelector('.help-toc summary').click()`)
  await a.page.eval(`document.querySelector('.help-toc a').focus()`)
  // Down goes to the next link, or first scrolls towards one that is out of sight.
  const second = () => a.page.eval(`document.activeElement === document.querySelectorAll('.help-toc a')[1]`)
  for (let i = 0; i < 40 && !await second(); i++) { await a.page.key('ArrowDown'); await new Promise((d) => setTimeout(d, 150)) }
  ok(await second(), 'the down arrow didn’t move to the next link')
  ok(await a.page.eval(`!!document.querySelector('.help-next a')`), 'no next guide')
  await a.press('All guides')
  await a.type('Search help', 'password')
  await a.see('for “password”')
  ok(await a.page.eval(`document.querySelectorAll('.help-hits mark').length > 0`), 'no match is marked')
  await a.type('Search help', 'zzqqxx')
  await a.see('Nothing found for “zzqqxx”.')
  await a.go('/help/no-such-guide')
  await a.see('There’s no guide here')
  const c = await person()
  await c.go('/')
  await c.press('Help')
  await c.see('Back to the sign-in page')
  await c.press('Accounts and profiles')
  await c.see('On this page')
  await c.press('Back to the sign-in page')
  await c.see('Who’s watching?')
})

test('the owner’s own notice is written, and read by anyone', async () => {
  await a.go('/settings/legal')
  await a.type('Your notice', 'Quiet after ten.\nAsk before you add a device.')
  await a.type('Contact', 'the blue door, floor 2')
  await a.press('Save')
  await a.told('Saved')
  await a.see('From this server’s owner')
  const c = await person()
  await c.go('/legal')
  await c.see('Quiet after ten.')
  await c.see('the blue door, floor 2')
  ok(!await c.has('Only you see this form'), 'the form is shown to someone signed out')
  await a.type('Your notice', '')
  await a.type('Contact', '')
  await a.press('Save')
  await a.gone('From this server’s owner')
})

test('a device is connected from its QR code, and /away says how', async () => {
  const c = await person()
  await c.go('/away')
  await c.see('Sign in on a device you already use.')
  // By a name, as another device reaches it: then there is a QR code to scan.
  await c.page.go(base.replace('127.0.0.1', 'witty.test') + '/')
  await c.press('Other ways to sign in')
  await c.press('Sign in with your phone')
  await c.see('The code works until')
  ok(await c.page.eval(`!!document.querySelector('.app-qr [aria-label^="QR code that opens"], .app-qr [role=img]')`), 'no QR code')
  const code = await c.page.eval(`[...document.querySelector('.app-code').querySelectorAll('b')].map((x) => x.textContent).join('')`)
  await a.go('/pair#' + code)
  await a.see('Connect a device')
  await a.see('Is this the device?')
  // The server may still be slowing answers down, which it says in a note: then it is pressed again.
  for (let i = 0; i < 6 && await a.offers('Refuse'); i++) { await a.press('Refuse'); await a.gone('Is this the device?', 4000).catch(() => {}) }
  await a.gone('Is this the device?')
  await c.see('Get a new code')
  await a.go('/')
})

test('the legal page is there for anyone, and in Settings', async () => {
  await a.go('/legal')
  await a.page.until(`location.pathname === '/settings/legal'`)
  await a.see('Last changed')
  const c = await person()
  await c.go('/')
  await c.press('Legal')
  await c.see('Last changed')
  ok(await c.page.eval(`document.querySelectorAll('.legal-services li').length > 0`), 'the outside services are missing')
  await c.press('Back to the sign-in page')
  await c.see('Who’s watching?')
})

test('a newer version is said on the Updates page, with what is new', async () => {
  // What GitHub would have told the server: this test reaches nothing outside.
  const answer = { current: '0.0.1', phase: 'idle', done: 0, total: 0, canApply: true, method: 'docker', page: 'https://example.org', latest: { version: '99.0.0', title: 'Test release', notes: '- A made-up change', changes: [], url: 'https://example.org/99', prerelease: false, signed: true, size: 1 } }
  const { identifier } = await a.page.send('Page.addScriptToEvaluateOnNewDocument', { source: `{
    const real = window.fetch
    window.fetch = (at, ...rest) => new URL(at.url || at, location.href).pathname === '/api/v2/update'
      ? Promise.resolve(new Response(${JSON.stringify(JSON.stringify(answer))}, { headers: { 'Content-Type': 'application/json' } })) : real(at, ...rest)
  }` })
  await a.go('/settings/updates')
  await a.see('Version 99.0.0 is available.')
  await a.see('What’s new')
  await a.page.send('Page.removeScriptToEvaluateOnNewDocument', { identifier })
})

test('pages opened one after another all load: none that was left keeps a connection', async () => {
  for (let i = 0; i < 9; i++) {
    await a.go(i % 2 ? '/settings/about' : '/settings/people')
    await a.see(i % 2 ? 'API version' : 'Everyone with an account on this server.', 8000)
    // Long enough for its live stream to open.
    await new Promise((d) => setTimeout(d, 400))
  }
})

// The module manager, on a store of made-up modules on this computer. None of them holds a program.
let shop
const atlas = (version, more = {}) => ({ version, asks: [['data']], more: { declares: { libraryKinds: [{ id: 'atlas.maps', label: 'Maps' }] } }, ...more })
const offers = (atlases) => [
  { id: 'atlas', name: 'Atlas', summary: 'Draws maps that nobody asked for.', categories: ['maps'], versions: atlases },
  { id: 'kettle', name: 'Kettle', summary: 'Says when the water is hot.', versions: [{ version: '1.0.0' }] },
  { id: 'sketch', name: 'Sketch', summary: 'Half a drawing board.', versions: [{ version: '0.1.0', status: 'incomplete' }] },
]

test('a store is added by its address and key, and can be left out, checked and removed', async () => {
  shop = await openStore()
  shop.offer(offers([atlas('1.0.0')]))
  await a.go('/settings/modules')
  await a.see('No modules yet')
  await a.press('Other stores')
  await a.press('Add a store')
  await a.press('Look at it')
  same(await a.wrong(), ['Type the store’s address.'], 'what is wrong')
  await a.type('Address', shop.url)
  await a.press('It’s on my home network')
  await a.press('Look at it')
  // The home network is only looked at for someone who has just given their password.
  await new Promise((d) => setTimeout(d, 700))
  if (await a.has('Confirm it’s you')) await a.confirm(ownWord)
  await a.see('It offers 3 modules: Atlas, Kettle, Sketch')
  await a.type('Name', 'Corner shop')
  ok(await a.page.eval(`window.see.button('Add this store').disabled`), 'a store can be added without trusting it')
  await a.press('I trust whoever runs this store')
  await a.press('Add this store')
  await a.see('Corner shop')
  await a.press('Use Corner shop')
  await a.page.until(`window.see.button('Check Corner shop')?.disabled`, 9000, 'the store to be left out')
  await a.press('Use Corner shop')
  await a.press('Check Corner shop')
  await a.press('Remove Corner shop')
  await a.see('Modules you installed from it stay')
  await a.press('Cancel')
})

test('modules are found by words and filters, and one is opened', async () => {
  await a.go('/settings/modules?tab=browse')
  await a.see('Draws maps that nobody asked for.')
  await a.type('Find a module', 'maps')
  await a.see('1 module')
  ok(!await a.has('Kettle'), 'the search left Kettle in')
  await a.type('Find a module', 'no such thing')
  await a.see('No modules match')
  await a.press('Clear search and filters')
  await a.choose('Category', 'maps')
  await a.see('1 module')
  await a.press('Clear search and filters')
  await a.press('Installed')
  await a.see('No modules yet')
  await a.press('Browse modules')
  await a.press('Atlas')
  await a.see('What it asks for')
  await a.see('Version 1.0.0 of Atlas')
})

// Each thing there is to know before installing has its own tick.
const accept = async (who) => {
  for (let i = 0; i < await who.page.eval(`document.querySelectorAll('[role=alertdialog] [role=checkbox]').length`); i++) {
    await who.page.eval(`document.querySelectorAll('[role=alertdialog] [role=checkbox]')[${i}].click()`)
    await new Promise((d) => setTimeout(d, 200))
  }
}

test('a module is installed from a store, turned on, renamed in its kind of library, and its licences are read', async () => {
  await a.press('Install')
  await a.see('want it anyway')
  await accept(a)
  await a.press('Install anyway')
  await a.page.until(`window.see.has('Confirm it’s you') || window.see.toast('Atlas 1.0.0 is installed.')`, 40000, 'Atlas to install')
  if (await a.has('Confirm it’s you')) await a.confirm(ownWord)
  await a.told('Atlas 1.0.0 is installed.')
  await a.see('In use')
  await a.press('Atlas is on')
  await a.see('Turn on Atlas?')
  await a.see('The test asks for data.')
  await a.press('Turn on')
  await a.told('Atlas is on')
  await a.press('Rename Maps')
  await a.type('Name', 'Charts')
  await a.press('Save')
  await a.see('Kind of library: Charts')
  await a.press('Rename Charts')
  await a.press('Use the usual name')
  await a.see('Kind of library: Maps')
  await a.press('Read licenses')
  await a.see('The made-up licence of Atlas.')
  await a.press('Close')
})

test('a version that isn’t finished says so, and is installed only once that is accepted', async () => {
  await a.go('/settings/modules/sketch')
  await a.press('Install')
  await a.see('It has no sound yet.')
  ok(await a.page.eval(`window.see.button('Install anyway').disabled`), 'it can be installed without accepting')
  await accept(a)
  await a.press('Install anyway')
  await a.told('Sketch 0.1.0 is installed.')
  await a.see('It runs because someone accepted a risk')
})

test('updates are looked for, made for one module or all of them, and taken back', async () => {
  shop.offer(offers([atlas('1.1.0'), atlas('1.0.0')]))
  await a.go('/settings/modules?tab=updates')
  await a.see('Everything is up to date')
  await a.press('Check for updates')
  await a.see('1 update is ready')
  await a.press('Update Atlas')
  await a.told('Atlas 1.1.0 is installed.')
  await a.see('Everything is up to date')
  await a.go('/settings/modules/atlas')
  await a.press('Go back')
  await a.see('Go back to version 1.0.0?')
  await a.press('Go back')
  await a.told('Atlas went back to version 1.0.0')
  // Going back keeps it at that version until someone lets it update again.
  await a.see('Version 1.1.0 is out, and this one is kept')
  await a.press('Keep this version')
  await a.see('Version 1.1.0 is ready')
})

test('an update that asks for more waits until someone agrees', async () => {
  shop.offer(offers([atlas('1.2.0', { asks: [['data'], ['library.read']] }), atlas('1.0.0')]))
  await a.go('/settings/modules?tab=updates')
  await a.press('Check for updates')
  await a.press('Update Atlas')
  await a.press('Look at what Atlas asks for')
  await a.see('Version 1.2.0 asks for more')
  await a.press('Look at it')
  await a.see('The test asks for library.read.')
  await a.press('Agree and update')
  await a.told('Atlas is now version 1.2.0')
})

test('a package is installed from a file, once it has said what it is', async () => {
  const file = join(data, 'lantern.wmod')
  writeFileSync(file, pack(shop.maker, { id: 'lantern', name: 'Lantern', version: '2.0.0', summary: 'Lights the way.', asks: [['data']] }))
  await a.go('/settings/modules')
  await a.press('Install from a file')
  await a.see('Choose a module’s package')
  await a.page.send('DOM.enable')
  const { result } = await a.page.send('Runtime.evaluate', { expression: `document.querySelector('[role=dialog] input[type=file]')` })
  await a.page.send('DOM.setFileInputFiles', { files: [file], objectId: result.objectId })
  await a.see('Install Lantern 2.0.0?')
  await a.see('The test asks for data.')
  await a.press('Install')
  await a.told('Lantern 2.0.0 is installed')
  await a.see('Lantern')
})

test('a module is removed with its data or without, and what happened is written down', async () => {
  await a.go('/settings/modules')
  await a.press('Remove Lantern')
  await a.press('Keep its data')
  await a.see('Its data is deleted for good.')
  await a.press('Remove')
  await a.told('Lantern removed')
  await a.press('What happened')
  await a.see('Removed · lantern')
  await a.see('Its data went too.')
  await a.see('Went back to an earlier version · atlas')
  await a.press('Refresh')
  await a.see('Installed · atlas')
})

test('a picture is shared with someone who has no account, until the link is ended', async () => {
  // Two pictures as a scan would have found them.
  const file = join(data, 'harbour.png')
  writeFileSync(file, Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAoAAAAKCAIAAAACUFjqAAAAEklEQVR42mPQiFqABzGMSmNDAGzqcUmrjbvRAAAAAElFTkSuQmCC', 'base64'))
  const db = new DatabaseSync(join(data, 'server.db'))
  db.exec('PRAGMA busy_timeout = 5000')
  db.exec("INSERT INTO libraries (id, name, kind, created_at) VALUES (900, 'Pictures', 'photos', 0)")
  const add = (id, title) => {
    db.prepare("INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at) VALUES (?, 900, 'photo', ?, ?, ?, 0, 0)").run(id, title, title, title)
    const own = join(data, title + '.png')
    copyFileSync(file, own)
    db.prepare('INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?, 0, ?, ?, 0)').run(id, own, statSync(file).size)
  }
  add(901, 'Harbour'); add(902, 'Beach')
  db.close()

  const share = async (path, name) => {
    await a.go(path)
    await a.see('Share “' + name + '”')
    await a.choose('Ends after', '7')
    await a.press('Make a link')
    await a.see('This is the only time the link is shown')
    const link = await a.field('Link to share', 'value')
    ok(/\/s\/[A-Za-z0-9_-]{43}$/.test(link), 'no link: ' + link)
    return new URL(link).pathname
  }
  const one = await share('/share/901', 'Harbour')
  const two = await share('/share/901,902?title=Summer', 'Summer')

  // Someone who has never been here.
  const c = await person()
  await c.go(one)
  const drawn = "[...document.querySelectorAll('.gal-viewer img.gal-img')].some((i) => i.complete && i.naturalWidth > 0)"
  await c.page.until(drawn, 15000, 'the picture')
  ok(!await c.offers('Download'), 'a download that was not allowed is offered')
  await c.press('Close')
  await c.see('Shared with you')
  ok(!await c.offers('Settings'), 'a way into the server')
  await c.go(two)
  await c.press('Beach')
  await c.see('2 of 2')
  await c.press('Previous')
  await c.see('1 of 2')
  await c.page.until(drawn, 15000, 'the first picture')

  await a.go('/settings/sharing')
  await a.see('Summer')
  await a.see('opened 1 time')
  const answers = (status) => a.page.until("fetch('/api/v2" + one.replace('/s/', '/shared/') + "').then((r) => r.status === " + status + ')', 10000, 'the link to answer ' + status)
  await a.press('Allow links')
  await answers(404)
  await a.press('Allow links')
  await answers(200)
  await a.press('End the link to “Summer”')
  await a.see('Anyone who has it will no longer be able to open it.')
  await a.press('End link')
  await a.told('Link ended')
  await c.go(two)
  await c.see('This link has ended, or it was never valid.')
})

// A remote's keys, as a television's browser sends them.
const KEYS = { ArrowUp: 38, ArrowDown: 40, ArrowLeft: 37, ArrowRight: 39, Enter: 13, Escape: 27, GoBack: 461, PageUp: 33, PageDown: 34, Backspace: 8 }
const remote = async (key) => {
  for (const type of ['rawKeyDown', 'keyUp']) await a.page.send('Input.dispatchKeyEvent', { type, key, code: key, windowsVirtualKeyCode: KEYS[key] })
  // What the key set going (a page change, the menu drawn again) starts with the next frames.
  await a.page.eval('new Promise((d) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(d, 60))))')
}
const at = (path) => a.page.until(`location.pathname === ${JSON.stringify(path)}`, 20000, `the page ${path}`)
const inMenu = (words) => a.page.until(`(() => { const e = document.activeElement; return !!e?.closest('.sdui-frame') && (e.getAttribute('aria-label') || e.textContent).trim() === ${JSON.stringify(words)} })()`, 10000, `“${words}” in the menu to have the focus`)
const tvPicture = async (name) => { if (shots) { mkdirSync(shots, { recursive: true }); writeFileSync(join(shots, name + '.png'), await a.page.shot()) } }

test('TV mode is turned on for this device in Settings, kept, and drawn as a television', async () => {
  await a.page.send('Emulation.setDeviceMetricsOverride', { width: 1920, height: 1080, deviceScaleFactor: 1, mobile: false })
  await a.go('/settings/tv-mode')
  await a.press('TV mode')
  await a.page.until(`document.documentElement.matches('.tv-mode.ten-foot')`, 10000, 'TV mode')
  await a.go('/')
  ok(await a.page.eval(`document.documentElement.matches('.tv-mode.ten-foot')`), 'TV mode was not kept')
  await a.page.until(`/^tv/.test(document.querySelector('.app-framed')?.dataset.navStyle || '') && !!document.querySelector('.sdui-frame-stop')`, 40000, 'a television’s menu')
  // Something has the focus by itself: a remote has nothing to see until then.
  await a.page.until(`document.activeElement?.closest('main') && document.activeElement.id !== 'main'`, 20000, 'the focus on the page')
  await tvPicture('tv-home')
})

test('in TV mode the menu’s tabs are stepped through, and Back goes up to it, to Home, and no further', async () => {
  await remote('GoBack')
  await inMenu('Home')
  await remote('PageDown'); await at('/libraries'); await inMenu('Libraries')
  await remote('PageUp'); await at('/'); await inMenu('Home')
  await remote('PageUp'); await at('/'); await inMenu('Home')
  await remote('PageDown'); await at('/libraries'); await inMenu('Libraries')
  await remote('ArrowDown')
  await a.page.until(`!!document.activeElement?.closest('main')`, 10000, 'the focus in the tab')
  await a.page.eval('window.wasOn = document.activeElement')
  await remote('Escape'); await inMenu('Libraries')
  await remote('ArrowDown')
  ok(await a.page.eval('document.activeElement === window.wasOn'), 'coming back down did not go where the focus was left')
  await remote('GoBack'); await inMenu('Libraries')
  await remote('GoBack'); await at('/'); await inMenu('Home')
  await remote('GoBack'); await at('/')
  // A page opened from a tab goes back to it.
  await a.go('/you')
  await a.page.until(`document.activeElement?.textContent === 'Switch account'`, 20000, 'the focus on Switch account')
  await tvPicture('tv-you')
  await a.page.eval(`[...document.querySelectorAll('.tv-you .sm-row')].find((x) => x.textContent.includes('Language')).click()`)
  await at('/settings/language')
  await remote('GoBack'); await at('/you')
})

test('in TV mode Search has letters a remote reaches, and searches what they write', async () => {
  await a.go('/search')
  await a.page.until(`document.querySelectorAll('.tvm-key').length === 39`, 40000, 'the keyboard')
  await a.page.until(`document.activeElement?.closest('main') && document.activeElement.id !== 'main'`, 20000, 'the focus on the page')
  for (const k of ['K', 'I', 'T', 'E', 'Space', 'F', 'Delete']) await a.page.eval(`[...document.querySelectorAll('.tvm-key')].find((x) => x.textContent === '${k}').click()`)
  await a.page.until(`new URLSearchParams(location.search).get('q') === 'Kite'`, 10000, 'the search for “Kite”')
  await tvPicture('tv-search')
  await a.page.eval(`document.querySelector('.tvm-key').focus()`)
  await remote('Backspace'); await inMenu('Search')
})

test('in TV mode an editor is a card that says where to change it, and says what is set now', async () => {
  await a.go('/settings/libraries')
  await a.see('Leave TV mode to change this.')
  ok(!await a.offers('Add library'), 'the editor is there all the same')
  await a.page.until(`document.activeElement?.textContent === 'Leave TV mode'`, 10000, 'the focus on Leave TV mode')
  await tvPicture('tv-card-computer')
  // A television has nowhere else to go: the address, and a code a phone can open.
  await a.go('/settings/libraries?client=tv')
  await a.see('Change this from a computer or phone.')
  await a.page.until(`!!document.querySelector('.tvl-card .qr')`, 10000, 'the code')
  ok((await a.page.eval(`document.querySelector('.tvl-card .tvl-address').textContent`)).endsWith('/settings/libraries'), 'the address')
  ok(!await a.offers('Leave TV mode'), 'a television is told to leave TV mode')
  await tvPicture('tv-card-television')
  await remote('GoBack')
  // Some pages can be read, with nothing to change.
  await a.go('/settings/people')
  await a.see('Profiles: shown only')
  ok(await a.page.eval(`document.querySelector('.tvl-looking').matches(':disabled') && [...document.querySelectorAll('.tvl-looking button')].every((b) => b.matches(':disabled'))`), 'something can be pressed')
  await tvPicture('tv-shown-only')
  // And one part of a page that is otherwise whole.
  await a.go('/settings/general?client=desktop')
  await a.press('Change')
  await a.see('Name and logo')
  await a.press('Leave TV mode')
  await a.page.until(`!document.documentElement.matches('.tv-mode')`, 10000, 'the normal layout')
  await a.see('You left TV mode to change something here.')
  await a.press('Back to TV mode')
  await a.page.until(`document.documentElement.matches('.tv-mode')`, 10000, 'TV mode again')
})

test('the address turns TV mode off, and a page keeps no trace of it', async () => {
  await a.go('/?tv=0')
  await a.page.until(`!!document.querySelector('.sdui-frame-stop') && !document.documentElement.matches('.tv-mode')`, 40000, 'the normal layout')
  await a.page.eval(`localStorage.removeItem('wms.tvclient'); sessionStorage.removeItem('wms.tvmode.return')`)
  await a.go('/you'); await at('/settings/account')
  await a.page.send('Emulation.clearDeviceMetricsOverride')
})

test('an address with nothing at it says so', async () => {
  await a.go('/settings/no-such-page')
  await a.see('There’s no page here')
  ok(await a.offers('Go to Home'), 'no way home')
})

// Pages drawn right to left (and in English, for the pictures), on a computer and a phone: text written left to right
// keeps its order and shows its start, and nothing is wider than the screen. `then` looks at one page more closely.
async function lookedAt(paths, then = async () => {}) {
  const wrong = []
  let pages = 0
  const languages = shots ? ['ar', 'he', 'en'] : ['ar', 'he']
  const all = [...new Set(['/', '/settings/general', '/settings/libraries', '/settings/modules', '/settings/modules/atlas', '/settings/modules/stores', '/settings/modules/history', '/settings/people', '/settings/account', '/settings/quality', '/settings/formats', '/settings/licenses', '/settings/legal', '/pair', '/settings/about', '/help', '/help/supported-formats', '/settings/lyrics', '/settings/logs', '/settings/logs?tab=levels', '/settings/logs?tab=modules', '/settings/logs?tab=files', '/settings/logs?tab=crashes', '/settings/logs?tab=bundle', '/settings/backup', '/settings/updates', '/settings/data-folder', ...paths])]
  for (const lang of languages) {
    await a.page.eval(`localStorage.setItem('wms.uiLanguage', '${lang}')`)
    for (const [width, height] of [[1280, 900], [390, 844]]) {
      await a.page.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false })
      for (const path of all) {
        await a.go(path)
        await a.page.until(`document.readyState === 'complete' && document.querySelector('.app-framed') && !document.querySelector('.spinner, .skel, [aria-busy="true"]')`, 40000, `${path} in ${lang}`)
        // The menu around the page comes a moment after it.
        await a.page.until(`!!document.querySelector('.app-framed .sdui-frame-stop')`, 40000, `the menu of ${path} in ${lang}`)
        same(await a.page.eval('document.documentElement.dir'), lang === 'en' ? 'ltr' : 'rtl', `the direction of ${path} in ${lang}`)
        await then(path, lang)
        for (const x of await a.page.eval(CHECK)) wrong.push(`${lang} ${width} ${path}: ${x.what}: “${x.text}” (${x.where})`)
        const over = await a.page.eval('document.documentElement.scrollWidth - innerWidth')
        if (over > 1) wrong.push(`${lang} ${width} ${path}: ${over}px wider than the screen`)
        if (shots) { mkdirSync(shots, { recursive: true }); writeFileSync(join(shots, `${lang}-${width}${path.replace(/[^a-z0-9]+/gi, '-')}.png`), await a.page.shot()) }
        pages++
      }
    }
  }
  await a.page.send('Emulation.clearDeviceMetricsOverride')
  await a.page.eval(`localStorage.setItem('wms.uiLanguage', 'en')`)
  await a.go('/')
  ok(!wrong.length, wrong.length + ' wrong: ' + [...new Set(wrong)].slice(0, 12).join(' | '))
  same(pages, all.length * languages.length * 2, 'the pages looked at')
}
test('lyrics from online and karaoke are set up, and nothing is asked for until it is turned on', async () => {
  await a.go('/settings/lyrics')
  await a.see('Find lyrics online')
  const off = (label) => a.page.eval(`!!(window.see.field(${JSON.stringify(label)}) || window.see.button(${JSON.stringify(label)}))?.disabled`)
  for (const label of ['Use LRCLIB’s public service', 'Address of your LRCLIB server', 'Musixmatch key']) ok(await off(label), `“${label}” waits for lyrics online`)
  await a.press('Find lyrics online')
  ok(!await off('Address of your LRCLIB server'), 'the address opens')
  await a.type('Address of your LRCLIB server', 'ftp://nowhere')
  await a.press('Save changes')
  await a.page.until(`window.see.wrong().length === 1`, 40000, 'the wrong address to be marked')
  await a.type('Address of your LRCLIB server', 'http://127.0.0.1:9/')
  await a.type('Musixmatch key', 'made-up-key')
  await a.choose('Make karaoke versions automatically', 'admin')
  await a.choose('Space for karaoke versions', '10240')
  await a.press('Save changes')
  await a.told('Settings saved')
  await a.go('/settings/lyrics')
  await a.see('Key saved')
  same([await a.field('Address of your LRCLIB server', 'value'), await a.field('Make karaoke versions automatically', 'value'), await a.field('Space for karaoke versions', 'value')], ['http://127.0.0.1:9/', 'admin', '10240'], 'what was saved')
  ok(!(await a.page.eval('document.documentElement.outerHTML')).includes('made-up-key'), 'the key is never sent back')
  // Another key is asked for only when Change is pressed, and the saved one can stay or go.
  await a.press('Change the Musixmatch key')
  await a.press('Keep the saved key')
  await a.see('Key saved')
  await a.press('Remove Musixmatch key')
  await a.gone('Key saved')
  await a.press('Forget them')
  await a.told('Lyrics from online forgotten')
  await a.choose('Make karaoke versions automatically', 'never')
  await a.press('Discard')
  same(await a.field('Make karaoke versions automatically', 'value'), 'admin', 'the choice after Discard')
})

test('the ways karaoke removes the voice are listed, with nothing to install', async () => {
  await a.go('/settings/lyrics')
  await a.see('Ways to remove the voice')
  await a.see('Coming later')
})

// Half a minute of nothing, as a player hears it: made here, so no test ever makes a sound.
function silence(seconds) {
  const rate = 8000, size = rate * 2 * seconds, wav = Buffer.alloc(44 + size)
  wav.write('RIFF', 0); wav.writeUInt32LE(36 + size, 4); wav.write('WAVEfmt ', 8)
  wav.writeUInt32LE(16, 16); wav.writeUInt16LE(1, 20); wav.writeUInt16LE(1, 22); wav.writeUInt32LE(rate, 24); wav.writeUInt32LE(rate * 2, 28); wav.writeUInt16LE(2, 32); wav.writeUInt16LE(16, 34)
  wav.write('data', 36); wav.writeUInt32LE(size, 40)
  return wav
}

test('a song’s words are beside it as it plays: a line goes to its place, and their timing is moved and kept', async () => {
  const songs = mkdtempSync(join(tmpdir(), 'witty-songs-'))
  try {
    writeFileSync(join(songs, 'Made Up Song.wav'), silence(30))
    writeFileSync(join(songs, 'Made Up Song.lrc'), '[00:02.00]the first made-up line\n[00:12.00]the second made-up line\n[00:24.00]the third made-up line\n')
    const call = (path, method = 'GET', body) => a.page.eval(`fetch('/api/v2${path}', { method: '${method}'${body ? `, headers: { 'Content-Type': 'application/json' }, body: ${JSON.stringify(JSON.stringify(body))}` : ''} }).then((r) => r.json().catch(() => ({ ok: r.ok })))`)
    const library = await call('/libraries', 'POST', { name: 'Made up songs', kind: 'music', folders: [songs] })
    ok(library.id, 'the library wasn’t added: ' + JSON.stringify(library))
    let song
    for (let i = 0; i < 150 && !song; i++) {
      song = (await call(`/items?library=${library.id}&kind=track`)).items?.[0]
      if (!song) await new Promise((d) => setTimeout(d, 200))
    }
    ok(song, 'the song wasn’t found')
    const now = () => a.page.eval(`document.querySelector('.ap-video').currentTime`)
    await a.go(`/play/${song.id}?from=start`)
    await a.press('Lyrics')
    await a.see('the first made-up line')
    await a.page.eval(`document.querySelector('.ap-video').pause()`)
    await a.press('0:12: the second made-up line')
    await a.page.until(`document.querySelector('.ap-lines .now')?.textContent === 'the second made-up line'`, 40000, 'the line being sung to be marked')
    const at = await now()
    ok(at >= 11.9 && at < 14, `the line went to ${at}`)
    if (shots) { mkdirSync(shots, { recursive: true }); writeFileSync(join(shots, 'lyrics.png'), await a.page.shot()) }
    // Two presses at once are kept as one change.
    await a.press('Later'); await a.press('Later')
    await a.see('+0.50 s')
    for (let i = 0; (await call(`/music/lyrics/${song.id}`)).offsetMs !== 500; i++) {
      if (i > 50) throw new Error('the timing wasn’t kept')
      await new Promise((d) => setTimeout(d, 100))
    }
    await a.press('Hide the lyrics')
    await a.press('Lyrics')
    await a.see('+0.50 s')
    await a.press('Reset')
    await a.see('On time')
    for (let i = 0; (await call(`/music/lyrics/${song.id}`)).offsetMs !== 0; i++) {
      if (i > 50) throw new Error('the timing wasn’t put back')
      await new Promise((d) => setTimeout(d, 100))
    }
    await a.go('/')
    ok((await call(`/libraries/${library.id}`, 'DELETE')).ok, 'the library wasn’t removed again')
  } finally { rmSync(songs, { recursive: true, force: true }) }
})

// What an app tells the server went wrong, which the server writes in its log.
const report = (event) => a.page.eval(`fetch('/api/v2/logs/client', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: ${JSON.stringify(JSON.stringify({ app: 'test', events: [event] }))} }).then((r) => r.status)`)

// What the server says of its log, changed on its way by `edit`, a function's text: for what can't be made to happen here.
async function pretendLogs(edit) {
  const { identifier } = await a.page.send('Page.addScriptToEvaluateOnNewDocument', { source: `{
    const real = window.fetch
    window.fetch = async (at, how, ...rest) => {
      const path = new URL(at.url || at, location.href).pathname
      if (path === '/api/v2/logs/open') { window.opened = how.method; return new Response(null, { status: 204 }) }
      const answer = await real(at, how, ...rest)
      if (path !== '/api/v2/logs' || !answer.ok) return answer
      return new Response(JSON.stringify((${edit})(await answer.json())), { headers: { 'Content-Type': 'application/json' } })
    }
  }` })
  return () => a.page.send('Page.removeScriptToEvaluateOnNewDocument', { identifier })
}

test('the logs page says when it can’t be read, and when the log itself has a problem', async () => {
  await a.go('/settings/about')
  await a.page.send('Network.enable')
  await a.page.send('Network.setBlockedURLs', { urls: ['*/api/v2/logs'] })
  await a.go('/settings/logs')
  await a.see('Logs couldn’t be loaded')
  await a.page.send('Network.setBlockedURLs', { urls: [] })
  await a.press('Try again')
  await a.see('Newest first. Open a line for its details.')
  ok(!await a.has('The log has a problem'), 'a problem is said that isn’t there')
  const stop = await pretendLogs(`(x) => ({ ...x, files: [], canOpen: true, health: { ...x.health, problem: 'the shelf fell down', dropped: 3, waiting: 2 } })`)
  await a.go('/settings/logs?tab=files')
  await a.see('the shelf fell down')
  await a.see('2 lines are waiting to be written.')
  await a.see('3 lines were left out')
  await a.see('No log files yet')
  // Never on this computer's screen: only that it is asked for.
  await a.press('Open folder')
  await a.page.until(`window.opened === 'POST'`, 40000, 'the folder to be asked for')
  await stop()
})

test('an administrator opens Logs and chooses what is written, and it is kept', async () => {
  await a.go('/settings/general')
  await a.press('Logs')
  await a.see('Newest first. Open a line for its details.')
  await a.press('What to log')
  await a.page.until(`location.search === '?tab=levels'`)
  await a.choose('Library scans', 'debug')
  await a.told('Library scans: Everything')
  await a.press('Keep a trace of what the program was doing')
  await a.told('Saved')
  await a.press('Keep the last minutes in full detail')
  await a.page.until(`window.see.button('Keep the last minutes in full detail').getAttribute('aria-checked') === 'false'`, 40000, 'the last minutes to be off')
  await a.press('Keep the last minutes in full detail')
  await a.page.until(`window.see.button('Keep the last minutes in full detail').getAttribute('aria-checked') === 'true'`, 40000, 'the last minutes to be on')
  const trace = `window.see.button('Keep a trace of what the program was doing').getAttribute('aria-checked')`
  const chosen = await a.page.eval(trace)
  await a.go('/settings/logs?tab=levels')
  await a.see('Catch a problem')
  same([await a.field('Library scans', 'value'), await a.page.eval(trace)], ['debug', chosen], 'what was chosen')
  await a.choose('Library scans', 'info')
  await a.told('Library scans: Normal')
})

test('everything is recorded for a while, with the end shown on every tab, and stopped', async () => {
  await a.choose('How long to record', '10')
  await a.press('Record everything')
  await a.see('Recording everything until')
  await a.press('Files')
  await a.see('Recording everything until')
  await a.press('Stop')
  await a.gone('Recording everything until')
})

test('the log is searched for a line the server wrote, and a line is opened', async () => {
  same(await report({ message: 'the kettle would not boil', session: 'tea-41', request: 'req-77', stack: 'at kettle\nat kitchen', kind: 'js' }), 204, 'the report')
  await a.go('/settings/logs')
  await a.type('Search', 'the server is up')
  await a.page.until(`document.querySelectorAll('.lg-row').length === 1 && window.see.has('the server is up')`, 40000, 'the one line')
  await a.page.eval(`document.querySelector('.lg-head').focus()`)
  await a.enter()
  await a.page.until(`document.querySelector('.lg-head').getAttribute('aria-expanded') === 'true' && document.querySelector('.lg-attrs').innerText.includes('address')`, 40000, 'the line’s details')
  await a.type('Search', 'zzqqxx')
  await a.see('No lines match')
  await a.press('Clear filters')
  await a.page.until(`document.querySelectorAll('.lg-row').length > 3`, 40000, 'all lines')
  await a.choose('Show', 'error')
  await a.page.until(`!document.querySelector('.lg-row.lv-info, .lg-row.lv-warn')`, 40000, 'only errors')
  await a.see('the kettle would not boil')
  await a.page.eval(`document.querySelector('.lg-cats summary').click()`)
  await a.press('Discs')
  await a.see('No lines match')
  await a.press('Clear filters')
  await a.page.eval(`(() => { const f = window.see.field('Before'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(f, '2001-01-01T00:00'); f.dispatchEvent(new Event('input', { bubbles: true })) })()`)
  await a.see('No lines match')
  await a.press('Clear filters')
  await a.gone('No lines match')
})

test('one session is followed from start to end, and the arrows go line by line', async () => {
  await a.go('/settings/logs?session=tea-41')
  await a.see('Everything from session')
  await a.page.until(`document.querySelectorAll('.lg-row').length === 1`, 40000, 'the session’s one line')
  await a.page.eval(`document.querySelector('.lg-head').click()`)
  await a.see('at kitchen')
  await a.page.eval(`document.querySelector('.lg-head').focus()`)
  await a.page.key('ArrowDown')
  same(await a.page.eval(`document.activeElement.className`), 'lg-pre', 'the arrow goes into the open line')
  await a.press('Show the request that failed')
  await a.page.until(`!location.search.includes('session') && window.see.field('Search').value === 'req-77' && document.querySelectorAll('.lg-row').length === 1`, 40000, 'the request')
  await a.press('Clear filters')
  await a.press('Follow new lines')
  await a.see('Live')
  same(await report({ message: 'the kettle whistles', session: 'tea-42' }), 204, 'the second report')
  await a.see('the kettle whistles', 8000)
  await a.press('Follow new lines')
  await a.gone('Live')
  await a.press('Load older')
  await a.see('That’s everything the log files hold.')
})

test('lines are picked by module and by kind of work, and a module’s level is its own', async () => {
  same(await report({ message: 'the lid is stuck', module: 'blue-box', session: 'game-9' }), 204, 'the report')
  await a.go('/settings/logs?tab=modules')
  await a.see('No longer installed')
  await a.choose('How much blue-box logs', 'error')
  await a.told('blue-box: Errors only')
  await a.go('/settings/logs?tab=modules')
  await a.see('Recently:')
  same(await a.field('How much blue-box logs', 'value'), 'error', 'the module’s level')
  await a.choose('How much blue-box logs', '')
  await a.told('blue-box: Same as its area')
  await a.press('Show what blue-box logged')
  await a.page.until(`location.search === '?module=blue-box' && document.querySelectorAll('.lg-row').length === 1`, 40000, 'the module’s line')
  await a.press('Clear filters')
  await a.choose('Kind of work', 'game')
  await a.see('Choose one to see it from start to end:')
  await a.press('game-9')
  await a.see('Everything from session')
  await a.press('Back to all lines')
  await a.choose('Kind of work', 'audit')
  await a.see('Changes that are always recorded')
  await a.press('Clear filters')
  await a.gone('Changes that are always recorded')
})

test('the log files are listed and downloaded, and their folder is changed', async () => {
  const saved = join(data, 'saved')
  mkdirSync(saved)
  await a.page.send('Page.setDownloadBehavior', { behavior: 'allow', downloadPath: saved })
  const arrives = async (what, fits) => { for (let i = 0; i < 100; i++) { if (readdirSync(saved).some(fits)) return; await new Promise((d) => setTimeout(d, 100)) } throw new Error(`${what} never arrived: ${readdirSync(saved)}`) }
  await a.go('/settings/logs?tab=files')
  await a.page.until(`!!document.querySelector('.lg-files b')`, 40000, 'a log file')
  const file = await a.page.eval(`document.querySelector('.lg-files b').textContent`)
  ok(/^server-.*\.log$/.test(file), `the file is ${file}`)
  await a.press('Download ' + file)
  await arrives('the log file', (n) => n === file)
  await a.type('Log folder', 'not/a/full/path')
  await a.press('Use this folder')
  await a.see('The log folder must be a full path.')
  await a.type('Log folder', join(data, 'other-logs'))
  await a.press('Use this folder')
  await a.told('Log folder saved')
  await a.page.until(`document.querySelector('.lg-dir code').textContent.endsWith('other-logs')`, 40000, 'the new folder')
  await a.press('Use the usual folder')
  await a.page.until(`!document.querySelector('.lg-dir code').textContent.endsWith('other-logs')`, 40000, 'the usual folder')
})

test('the logs to send are previewed, with what is taken out, and downloaded', async () => {
  await a.go('/settings/logs?tab=bundle')
  await a.see('summary.json')
  await a.page.until(`document.querySelectorAll('.lg-count-list li').length > 0`, 40000, 'what is replaced')
  await a.press('1 day')
  await a.see('before compression')
  await a.press('Download logs as ZIP')
  const saved = join(data, 'saved')
  const zip = async (fits) => { for (let i = 0; i < 100; i++) { const n = readdirSync(saved).find(fits); if (n) return readFileSync(join(saved, n)).subarray(0, 2).toString(); await new Promise((d) => setTimeout(d, 100)) } throw new Error(`no ZIP: ${readdirSync(saved)}`) }
  same(await zip((n) => /^wittymediaserver-logs-sanitized-.*\.zip$/.test(n)), 'PK', 'the ZIP')
  await a.press('Sanitize for sharing')
  await a.see('This copy isn’t sanitized')
  await a.gone('What’s replaced')
  await a.see('Running for')
  await a.see('Data folder')
})

test('crash reports: none, then one on the banner, read, saved and deleted', async () => {
  await a.go('/settings/logs?tab=crashes')
  await a.see('No crashes')
  await a.press('Save what just happened')
  await a.type('What went wrong', 'the lights flickered')
  await a.press('Save')
  await a.told('Saved. It’s under Crash reports.')
  await a.page.until(`document.querySelector('.lg-pre.tall')?.textContent.includes('the lights flickered')`, 40000, 'the report’s text')
  ok(!await a.has('Mark as seen'), 'what someone saved is on the banner')
  await a.page.eval(`document.querySelector('[aria-label="Download: The last minutes"]').click()`)
  const saved = join(data, 'saved')
  for (let i = 0; !readdirSync(saved).some((n) => n.endsWith('.flight')); i++) { ok(i < 100, 'the last minutes never arrived'); await new Promise((d) => setTimeout(d, 100)) }
  // As the server writes one when a part of it crashes.
  writeFileSync(join(data, 'crash', 'crash-20260102-030405-abc123.txt'), 'WittyMediaServer 0.0.1 crash report: panic\n\nMessage: a teacup fell\n')
  await a.go('/settings/logs?tab=files')
  await a.see('Part of the server crashed on')
  await a.see('a teacup fell')
  await a.press('View')
  await a.page.until(`document.querySelector('.lg-pre.tall')?.textContent.includes('a teacup fell')`, 40000, 'the crash’s text')
  // Read is seen: the banner goes.
  await a.gone('Part of the server crashed on')
  writeFileSync(join(data, 'crash', 'crash-20260103-030405-abc124.txt'), 'WittyMediaServer 0.0.1 crash report: unclean stop\n\nMessage: the lights went out\n')
  await a.go('/settings/logs?tab=crashes')
  await a.see('The server stopped unexpectedly on')
  await a.press('Mark as seen')
  await a.gone('The server stopped unexpectedly on')
  const left = () => a.page.eval(`document.querySelectorAll('.lg-crashes > li').length`)
  for (let n = await left(); n > 0; n--) {
    await a.press(await a.page.eval(`document.querySelector('.lg-crashes [aria-label^="Delete the report"]').getAttribute('aria-label')`))
    await a.see('will be gone for good')
    await a.press('Delete')
    await a.page.until(`document.querySelectorAll('.lg-crashes > li').length === ${n - 1}`, 40000, 'the report to go')
  }
  await a.see('No crashes')
})

test('only administrators have Logs', async () => {
  const c = await person()
  await c.go('/')
  await c.press('sam')
  await c.type('Password', adultWord)
  await c.tryAt('Sign in')
  await c.is('sam')
  await c.go('/settings/logs')
  await c.page.until(`location.pathname !== '/settings/logs'`, 40000, 'the page to give way')
  ok(!await c.offers('Logs'), 'an adult is offered the logs')
})

// Where the backups of the next tests go, and what the browser saves: made here, and gone with the run.
const backups = mkdtempSync(join(tmpdir(), 'witty-backups-')), saved = mkdtempSync(join(tmpdir(), 'witty-saved-'))
process.once('exit', () => { for (const dir of [backups, saved]) try { rmSync(dir, { recursive: true, force: true }) } catch { /* held */ } })
const zips = (dir) => readdirSync(dir).filter((f) => f.endsWith('.zip'))
// As the page writes a size of less than a gigabyte.
const sizeText = (n) => n >= 1e6 ? `${(n / 1e6).toLocaleString('en', { maximumFractionDigits: n < 1e7 ? 1 : 0 })} MB` : `${Math.max(1, Math.round(n / 1e3))} KB`
let madeBackup = ''

test('a backup is made into a folder of your own, and listed with its size', async () => {
  await a.go('/settings/backup')
  await a.see('None yet.')
  await a.type('Folder', join(backups, 'not-there'))
  await a.press('Use this folder')
  await confirmed(a, `window.see.wrong().length`)
  await a.page.until(`window.see.wrong().some((w) => w.includes('no folder at'))`, 40000, 'why the folder can’t be used')
  await a.type('Folder', backups)
  await a.press('Use this folder')
  await a.told('Backups will go to')
  await a.type('Password for this backup', 'short')
  await a.press('Back up now')
  await a.see('Use at least 8 characters.')
  await a.type('Password for this backup', '')
  await a.press('Artwork')
  await a.press('Back up now')
  await a.see('The backup is made')
  same(zips(backups).length, 1, 'the backups in the folder')
  madeBackup = zips(backups)[0]
  await a.see(madeBackup)
  await a.see(sizeText(statSync(join(backups, madeBackup)).size) + ' ')
  await a.see('In your folder')
  await picture(a, 'backup')
})

test('ticking a part of a backup brings what it needs, and unticking takes what needs it', async () => {
  const on = (words) => a.page.eval(`window.see.button(${JSON.stringify(words)}).getAttribute('aria-checked')`)
  await a.go('/settings/backup')
  await a.see('Watch history and personal data')
  same([await on('Libraries and metadata'), await on('Watch history and personal data')], ['true', 'true'], 'at first')
  await a.press('Libraries and metadata')
  same([await on('Libraries and metadata'), await on('Watch history and personal data'), await on('Module settings')], ['false', 'false', 'true'], 'without the libraries')
  await a.press('Watch history and personal data')
  same([await on('Libraries and metadata'), await on('Watch history and personal data')], ['true', 'true'], 'with the history')
})

test('a backup is downloaded, and uploaded again to see what is in it; restoring asks first', async () => {
  await a.page.send('Page.setDownloadBehavior', { behavior: 'allow', downloadPath: saved })
  await a.press('Download ' + madeBackup)
  await a.see('It holds everyone’s account')
  await a.press('Download')
  await confirmed(a, `!document.querySelector('[role=alertdialog]')`)
  const size = statSync(join(backups, madeBackup)).size
  for (let i = 0; !(zips(saved).length === 1 && statSync(join(saved, zips(saved)[0])).size === size); i++) { ok(i < 100, 'the backup was not saved'); await new Promise((d) => setTimeout(d, 200)) }

  // One of the server's own is checked from its place in the list.
  await a.press('Restore ' + madeBackup)
  await a.see('What’s in it')

  await a.page.send('Page.setInterceptFileChooserDialog', { enabled: true })
  const give = async (file) => {
    await a.press('Choose a backup file')
    await a.page.until(`!!document.querySelector('body > input[type=file]')`)
    const { root } = await a.page.send('DOM.getDocument')
    const { nodeId } = await a.page.send('DOM.querySelector', { nodeId: root.nodeId, selector: 'body > input[type=file]' })
    await a.page.send('DOM.setFileInputFiles', { nodeId, files: [file] })
  }
  const broken = join(saved, 'broken.bin')
  writeFileSync(broken, 'not a backup at all')
  await give(broken)
  await a.see('This backup was refused, and nothing was changed')
  await give(join(saved, zips(saved)[0]))
  await a.see('What’s in it')
  await a.see('Every file in it checked out.')
  await a.see('Who can sign in afterwards')
  await a.see('alex (administrator)')
  await a.see('What happens to sign-ins, keys and modules')
  await picture(a, 'restore')
  await a.press('Restore this backup')
  await a.see('this can be undone')
  const off = () => a.page.eval(`window.see.button('Restore').disabled`)
  same(await off(), true, 'restoring is off before the word is typed')
  await a.type('Type RESTORE to confirm', 'restore')
  same(await off(), true, 'restoring is off with the word typed wrong')
  await a.type('Type RESTORE to confirm', 'RESTORE')
  same(await off(), false, 'restoring is off with the word typed right')
  await a.press('Cancel')
  await a.gone('Restore this backup?')
  ok(!(await a.page.eval(`fetch('/api/v2/backup').then((r) => r.json())`)).pending, 'a restore is waiting')
  await a.page.send('Page.setInterceptFileChooserDialog', { enabled: false })
})

test('a backup being made shows how far it is and can be stopped, and one that failed says why', async () => {
  const say = async (job) => {
    const end = await pretend(a, '/api/v2/backup', `return { ...x, job: { ...x.job, needsPassword: false, refused: false, problems: [], restarting: false, error: undefined, result: undefined, ...${JSON.stringify(job)} } }`)
    await a.go('/settings/backup')
    await end()
  }
  await say({ kind: 'create', running: true, phase: 'Copying files', done: 30000000, total: 40000000 })
  await a.see('Copying files')
  await a.see('30 MB of about 40 MB')
  same(await a.page.eval(`document.querySelector('[role=progressbar]').getAttribute('aria-valuenow')`), '75', 'how far it is')
  await a.press('Stop')
  await a.page.until(`performance.getEntriesByType('resource').some((e) => e.name.endsWith('/backup/cancel'))`, 40000, 'the server to be asked to stop')
  await say({ kind: 'create', running: false, done: 0, total: 0, error: 'The drive is full.' })
  await a.see('No backup was made')
  await a.see('The drive is full.')
  await say({ kind: 'inspect', running: false, done: 0, total: 0, needsPassword: true, file: madeBackup, error: 'It needs its password.' })
  await a.type('The backup’s password', 'any word at all')
  ok(await a.offers('Open it'), 'a sealed backup can’t be opened')
})

test('a checked backup says what it would contact, what is left out and what is wrong in it', async () => {
  const end = await pretend(a, '/api/v2/backup', `return { ...x, inspection: { name: 'made-up.zip', size: 1000, serverVersion: '1.2.3', createdAt: '2026-01-02T03:04:05Z', protected: true, needed: 5000000,
    parts: x.parts.filter((p) => p.id === 'users' || p.id === 'history').map((p) => ({ ...p, files: 1, bytes: 2000, rows: 3, hasFiles: true })),
    accounts: [{ name: 'morgan', admin: true, kind: 'admin' }], libraries: [], addresses: ['guide.example.org'], dropped: ['A folder outside the backup'], handEdited: ['one-title.txt'], problems: ['Line 4 can’t be read'], notes: ['Everyone signs in again.'] } }`)
  await a.go('/settings/backup')
  await end()
  for (const words of ['It’s sealed with a password.', 'morgan (administrator)', 'Addresses it would contact guide.example.org', 'Left out, on purpose A folder outside the backup', 'Metadata files changed by hand one-title.txt', 'Problems in those files Line 4 can’t be read', 'What happens to sign-ins, keys and modules Everyone signs in again.']) await a.see(words)
  // The history needs the libraries, which this one doesn't hold.
  await a.see('needs parts that are left out')
  const off = () => a.page.eval(`window.see.button('Restore this backup').disabled`)
  same(await off(), true, 'it can be restored without what it needs')
  await a.press('Watch history and personal data')
  same(await off(), false, 'it can’t be restored with all it needs')
})

test('a restore that waits can be taken back, and the last one undone, which asks first', async () => {
  // Only what the page is told: nothing is restored on the server of the tests.
  const end = await pretend(a, '/api/v2/backup', `return { ...x,
    pending: { mode: 'restore', parts: ['settings'], hasDatabase: true, at: '2026-01-02T03:04:05Z' },
    last: { ok: true, mode: 'restore', name: 'an-earlier-one.zip', parts: ['settings'], notes: ['Everyone signs in again.'], at: '2026-01-02T03:04:05Z' },
    safety: [{ name: 'before-restore-1', at: '2026-01-02T03:04:05Z' }] }`)
  await a.go('/settings/backup')
  await a.see('A restore is waiting')
  await a.press('Cancel it')
  await a.told('The restore was canceled')
  await a.see('an-earlier-one.zip')
  await a.press('Undo the last restore')
  await a.see('Undo the last restore?')
  await a.see('this can be undone too')
  await a.press('Keep things as they are')
  await a.gone('Undo the last restore?')
  await end()
})

test('a backup is deleted only after a yes', async () => {
  await a.go('/settings/backup')
  await a.press('Delete ' + madeBackup)
  await a.see('is deleted for good. This can’t be undone.')
  await a.press('Cancel')
  ok(existsSync(join(backups, madeBackup)), 'it went without a yes')
  await a.press('Delete ' + madeBackup)
  await a.press('Delete')
  await confirmed(a, `window.see.toast('Backup deleted')`)
  await a.told('Backup deleted')
  await a.page.until(`!window.see.button(${JSON.stringify('Delete ')} + ${JSON.stringify(madeBackup)})`, 40000, 'the backup to leave the list')
  ok(!existsSync(join(backups, madeBackup)), 'the file is still there')
})

test('backups are scheduled, and the schedule is kept', async () => {
  await a.go('/settings/backup')
  await a.see('Backups the server makes by itself')
  same(await a.field('Make a backup', 'value'), 'off', 'the schedule at first')
  await a.choose('Make a backup', 'weekly')
  await a.choose('Day', '3')
  await a.choose('Time', '4')
  await a.type('How many to keep', '0')
  await a.press('Save schedule')
  await a.see('A number from 1 to 365.')
  await a.type('How many to keep', '9')
  await a.press('Save schedule')
  await a.told('Schedule saved')
  const kept = async () => [await a.field('Make a backup', 'value'), await a.field('Day', 'value'), await a.field('Time', 'value'), await a.field('How many to keep', 'value')]
  await a.go('/settings/backup')
  await a.see('How many to keep')
  same(await kept(), ['weekly', '3', '4', '9'], 'the schedule kept')
  same(await a.field('Day', 'selectedOptions[0].textContent'), 'Wednesday', 'the day’s name')
  await a.type('How many to keep', '4')
  await a.see('Fewer than now')
  await a.press('Save schedule')
  await confirmed(a, `window.see.toast('Schedule saved')`)
  await a.page.until(`fetch('/api/v2/backup').then((r) => r.json()).then((x) => x.schedule.keep === 4)`, 40000, 'fewer to be kept')
  await a.choose('Make a backup', 'off')
  await a.press('Save schedule')
  await a.page.until(`fetch('/api/v2/backup').then((r) => r.json()).then((x) => x.schedule.frequency === 'off')`, 40000, 'the schedule to be off')
  // An empty folder is the data folder's own again.
  await a.type('Folder', '')
  await a.press('Use this folder')
  await a.told('Backups will go to the data folder')
})

test('updates say which version runs, and a check with no internet says it didn’t work', async () => {
  await a.go('/settings/updates')
  const { current } = await a.page.eval(`fetch('/api/v2/update').then((r) => r.json())`)
  await a.see('Version ' + current)
  await a.press('Check now')
  await a.see('The last check didn’t work:')
  await a.see('Last checked')
  const auto = () => a.page.eval(`window.see.button('Look for new versions').getAttribute('aria-checked')`)
  await a.page.until(`!!window.see.button('Look for new versions')`)
  const was = await auto()
  await a.press('Look for new versions')
  await a.told('Saved')
  await a.go('/settings/updates')
  await a.page.until(`!!window.see.button('Look for new versions')`)
  same(await auto(), was === 'true' ? 'false' : 'true', 'the switch after loading the page again')
  await a.press('Look for new versions')
  await a.told('Saved')
  await picture(a, 'updates')
})

test('a newer version is offered the way this copy can take it, and installing asks first', async () => {
  // What the server would say with a newer version out. Nothing is ever installed here.
  const say = async (more) => {
    const end = await pretend(a, '/api/v2/update', `return { ...x, checkError: undefined, latest: { version: '99.0.0', title: 'Test release', notes: '## Changes\\n\\n- One **new** thing', url: 'https://example.org/99', prerelease: false, signed: true, size: 52000000 }, ...${JSON.stringify(more)} }`)
    await a.go('/settings/updates')
    await a.see('Version 99.0.0 is available.')
    await end()
  }
  const none = await pretend(a, '/api/v2/update', `return { ...x, checkError: undefined, latest: undefined, checkedAt: '2026-01-02T03:04:05Z' }`)
  await a.go('/settings/updates')
  await none()
  await a.see('You have the newest version')
  await say({ canApply: true, method: 'apply' })
  ok(!await a.offers('Remind me later'), 'the banner says the same twice')
  same(await a.page.eval(`document.querySelector('a[href="https://example.org/99"]')?.textContent.includes('Release page on GitHub')`), true, 'the link to the release')
  await a.page.eval(`document.querySelector('details summary').click()`)
  await a.see('One new thing')
  await a.press('Install and restart')
  await a.see('The server starts again')
  await a.press('Cancel')
  await say({ canApply: true, method: 'apply', phase: 'downloading', done: 13000000, total: 52000000 })
  await a.see('Downloading the new version')
  same(await a.page.eval(`document.querySelector('[role=progressbar]').getAttribute('aria-valuenow')`), '25', 'how far the download is')
  ok(!await a.offers('Install and restart'), 'it can be started twice')
  await say({ canApply: true, method: 'apply', phase: 'verifying' })
  await a.see('Checking the signature and checksum')
  await say({ canApply: true, method: 'apply', phase: 'installing' })
  await a.see('Installing the new files')
  await say({ canApply: true, method: 'apply', phase: 'failed', error: 'The signature didn’t match.' })
  await a.see('The server keeps running the version it has. The signature didn’t match.')
  ok(await a.offers('Try again'), 'no Try again')
  await say({ canApply: false, method: 'installer', reason: 'This copy can’t replace its own files.', installer: { name: 'witty-test.pkg', size: 52000000, phase: 'failed', done: 0, error: 'It broke off.' } })
  await a.see('The installer didn’t download, and nothing was kept')
  ok(await a.offers('Try again'), 'no Try again for the installer')
  await say({ canApply: false, method: 'installer', installer: { name: 'witty-test.pkg', size: 52000000, phase: 'ready', done: 52000000 } })
  await a.see('Downloaded and checked.')
  ok(await a.offers('Save the installer'), 'no way to save the installer')
  await say({ canApply: false, method: 'docker', image: 'example.org/witty:test' })
  await a.see('docker compose pull')
  await a.see('docker pull example.org/witty:test')
  ok(!await a.offers('Install and restart'), 'a container offers to install by itself')
  await picture(a, 'updates-docker')
})

test('the data folder and the room left there are shown', async () => {
  await a.go('/settings/data-folder')
  await a.see(data.split(sep).pop())
  await a.see('free of')
})

test('a port set when the server started can’t be changed in Settings, and the addresses at home are there', async () => {
  await a.go('/settings/general')
  await a.see('Set when the server starts, by a flag or a variable.')
  same(await a.field('Port', 'disabled'), true, 'the port is off')
  await a.see('Addresses at home')
  await a.see('Phones and TVs can’t reach this server yet.')
})

const asked = (method, path, body) => a.page.eval(`fetch('/api/v2${path}', { method: '${method}', headers: { 'Content-Type': 'application/json' }, ${body ? `body: ${JSON.stringify(JSON.stringify(body))}` : ''} }).then(async (r) => { const t = await r.text(); if (!r.ok) throw new Error('${method} ${path}: ' + r.status + ' ' + t); return t ? JSON.parse(t) : null })`)

test('in Arabic and Hebrew, names and numbers written left to right keep their order and show their start', async () => {
  // As files are named: digits, dashes and brackets, which are what the bidi rules move; and too long for a phone.
  await asked('POST', '/libraries', { name: '00-evening_tapes (Step 2)-24bit-48khz-2019', kind: 'music', folders: [data] })
  await asked('POST', '/accounts', { name: 'Kim (Room 2) - 2019', role: 'kids' })
  const paths = ['/', '/settings/general', '/settings/libraries', '/settings/people', '/settings/account', '/settings/quality', '/settings/formats', '/settings/licenses', '/settings/legal', '/pair', '/settings/about', '/help', '/help/supported-formats']
  await lookedAt(paths, async (path, lang) => {
    if (path === '/settings/libraries') await a.see('00-evening_tapes')
    if (path === '/settings/people') await a.see('Kim (Room 2) - 2019')
    // Text written left to right still lines up with a page that runs the other way.
    if (path === '/settings/about' && lang !== 'en') same(await a.page.eval(`getComputedStyle(document.querySelector('.app-facts dd')).textAlign`), 'right', `the side of a fact in ${lang}`)
  })
})

// A small library of invented titles: two seconds of silence, and films that are only names with their notes beside them.
const REELS = 70
function invented() {
  const root = mkdtempSync(join(tmpdir(), 'witty-app-media-'))
  process.once('exit', () => rmSync(root, { recursive: true, force: true }))
  const put = (path, bytes) => { const f = join(root, path); mkdirSync(dirname(f), { recursive: true }); writeFileSync(f, bytes) }
  const wav = Buffer.alloc(44 + 32000)
  wav.write('RIFF', 0); wav.writeUInt32LE(36 + 32000, 4); wav.write('WAVEfmt ', 8); wav.writeUInt32LE(16, 16)
  wav.writeUInt16LE(1, 20); wav.writeUInt16LE(1, 22); wav.writeUInt32LE(8000, 24); wav.writeUInt32LE(16000, 28)
  wav.writeUInt16LE(2, 32); wav.writeUInt16LE(16, 34); wav.write('data', 36); wav.writeUInt32LE(32000, 40)
  put('Music/Lamplight Choir/An Uncommon Sort of Weather (Step 2)/00-lamplight_choir-an_uncommon_sort_of_weather__step_2-24bit-48khz-web-2019.wav', wav)
  put('Music/Lamplight Choir/An Uncommon Sort of Weather (Step 2)/01-lamplight_choir-the_slow_tide-24bit-48khz-web-2019.wav', wav)
  put('Music/עפרה/שירים/01 - שיר אחד - Song 1.wav', wav)
  const film = (name, title, year, minutes) => {
    // Empty, but as long as a film: anything under five megabytes is taken for a sample. It takes no room on the disk.
    put(`Films/${name}/${name}.mkv`, '')
    truncateSync(join(root, `Films/${name}/${name}.mkv`), 6 << 20)
    put(`Films/${name}/${name}.nfo`, `<?xml version="1.0" encoding="UTF-8"?>\n<movie><title>${title}</title><year>${year}</year><runtime>${minutes}</runtime><plot>A 4K-HDR10 test, 24-bit 48kHz.</plot><genre>Science Fiction</genre></movie>\n`)
  }
  film('2041 A Lantern Test (2018)', '2041: A Lantern Test', 2018, 130)
  film('Zebra Crossing (2020)', 'Zebra Crossing', 2020, 95)
  // More than a page is sent with.
  for (let n = 1; n <= REELS; n++) { const reel = `Reel ${String(n).padStart(3, '0')} (2001)`; put(`Reels/${reel}/${reel}.mkv`, ''); truncateSync(join(root, `Reels/${reel}/${reel}.mkv`), 6 << 20) }
  film('ספר הסרטים (2021)', 'ספר הסרטים', 2021, 88)
  // A show of three episodes, to renumber.
  for (const n of [1, 2, 3]) { put(`Shows/Harbour Lights/Season 01/Harbour Lights - S01E0${n}.mkv`, ''); truncateSync(join(root, `Shows/Harbour Lights/Season 01/Harbour Lights - S01E0${n}.mkv`), 6 << 20) }
  return root
}

test('scanned titles are listed, put in another order from the address, opened and found', async () => {
  const root = invented()
  await a.go('/settings/libraries')
  for (const [name, kind, folder] of [['Films', 'movies', 'Films'], ['Albums', 'music', 'Music'], ['Shows', 'shows', 'Shows'], ['Reels', 'movies', 'Reels']]) {
    await a.go('/settings/libraries')
    await addLibrary(name, kind === 'music' ? 'Music' : kind === 'shows' ? 'TV shows' : 'Movies', join(root, folder))
    // The long one is read while the others are looked at.
    if (name === 'Reels') continue
    const { libraries: now } = await asked('GET', '/libraries')
    const { id } = now.find((l) => l.name === name)
    for (const until = Date.now() + 120000; (await asked('GET', `/libraries/${id}/scan`)).scanning; await new Promise((d) => setTimeout(d, 500))) ok(Date.now() < until, `${name} never finished its scan`)
  }
  const { libraries } = await asked('GET', '/libraries')
  for (const name of ['Films', 'Albums']) made.push('/library/' + libraries.find((l) => l.name === name).id)
  for (const until = Date.now() + 60000; ; await new Promise((d) => setTimeout(d, 1000))) {
    await a.go(made[0])
    await new Promise((d) => setTimeout(d, 1500))
    if (await a.has('Zebra Crossing') && await a.has('2041: A Lantern Test')) break
    if (Date.now() > until) throw new Error('the films never came: ' + JSON.stringify(await asked('GET', '/libraries/' + made[0].split('/').pop() + '/scan')))
  }
  const order = () => a.page.eval(`(() => { const t = document.querySelector('main').innerText; return t.indexOf('2041: A Lantern Test') < t.indexOf('Zebra Crossing') })()`)
  same(await order(), true, 'by title')
  await a.go(made[0] + '?desc=1')
  await a.see('Zebra Crossing')
  same(await order(), false, 'from the end, as the address asks')
  const links = () => a.page.eval(`[...document.querySelectorAll('main a[href]')].map((x) => x.getAttribute('href'))`)
  const film = await a.page.eval(`[...document.querySelectorAll('main a[href]')].find((x) => (x.getAttribute('aria-label') || x.textContent).includes('A Lantern Test'))?.getAttribute('href')`)
  ok(film, 'the film has no link: ' + JSON.stringify(await links()))
  made.push(film)
  await a.go(film)
  await a.see('2041: A Lantern Test')
  await a.see('2018')
  await a.go('/search?q=Zebra')
  await a.see('Zebra Crossing')
  made.push('/search?q=20')
  await a.go(made[1])
  await a.see('An Uncommon Sort of Weather')
  const album = await a.page.eval(`[...document.querySelectorAll('main a[href]')].find((x) => (x.getAttribute('aria-label') || x.textContent).includes('An Uncommon Sort'))?.getAttribute('href')`)
  ok(album, 'the album has no link: ' + JSON.stringify(await links()))
  made.push(album)
  await a.go(album)
  await a.see('the_slow_tide')
})
const made = []

test('a long library goes on in the order its address asks for', async () => {
  const { libraries } = await asked('GET', '/libraries')
  const path = `/library/${libraries.find((l) => l.name === 'Reels').id}?desc=1`
  const shown = () => a.page.eval(`[...new Set([...document.querySelectorAll('main a[href]')].map((x) => /Reel (\\d+)/.exec(x.getAttribute('aria-label') || x.textContent)?.[1]).filter(Boolean))].map(Number)`)
  // Scanned a moment ago: opened again until its last one is there.
  for (const until = Date.now() + 180000; ; ) {
    await a.go(path); await new Promise((d) => setTimeout(d, 1500))
    if ((await shown())[0] === REELS && !(await asked('GET', path.replace('/library/', '/libraries/').split('?')[0] + '/scan')).scanning) break
    if (Date.now() > until) throw new Error('the last reel never came first: ' + (await shown()).slice(0, 5))
  }
  const first = (await shown()).length
  ok(first < REELS, `all ${first} came at once: this proves nothing`)
  for (let i = 0; i < 60 && (await shown()).at(-1) !== 1; i++) { await a.page.eval('window.scrollTo(0, document.documentElement.scrollHeight)'); await new Promise((d) => setTimeout(d, 300)) }
  const all = await shown()
  same(all, [...all].sort((x, y) => y - x), 'the order further down')
  same(all.at(-1), 1, 'the last one')
})

const key = async (k) => { for (const type of ['keyDown', 'keyUp']) await a.page.send('Input.dispatchKeyEvent', { type, key: k, ...(type === 'keyDown' ? { text: k } : {}) }) }
const listed = () => a.page.eval(`[...document.querySelectorAll('.mx-item .mx-title bdi')].map((x) => x.textContent)`)

test('titles with no match are found, left as they are, and brought back with undo', async () => {
  const review = await asked('GET', '/match/queue?limit=1')
  ok(review.total > 50, 'the invented titles are not waiting for a look: ' + JSON.stringify(review.counts))
  await a.go('/settings/matches')
  await a.see('Fix matches')
  const pages = Math.ceil(review.total / 50)
  await a.see(`Page 1 of ${pages}`)
  same((await listed()).length, 50, 'a page of titles')
  same(await a.page.eval(`document.querySelector('[role=tab][aria-selected=true] .mx-count')?.textContent`), String(review.total), 'the count on the tab')
  await a.press('Next')
  await a.see(`Page 2 of ${pages}`)
  ok((await a.page.eval('location.search')).includes('page=2'), 'the page is not in the address')
  // Typing in the search is typing: the keys of the list (L leaves a title) do nothing meanwhile.
  await a.type('Find a title', 'Reel 007')
  await a.page.until(`location.search.includes('search=Reel') && document.querySelectorAll('.mx-item').length === 1`, 40000, 'the one title searched for')
  same(await listed(), ['Reel 007 (2001)'], 'found')
  same((await asked('GET', '/meta/history')).history.length, 0, 'typing changed something')
  // Chosen with others, it is changed as one of a group, and that is undone as one.
  await a.press('Choose Reel 007')
  await a.see('1 title chosen')
  await a.press('Edit together')
  await a.type('Add tags', 'attic, to sort')
  await a.press('Change them')
  await a.see('1 title changed')
  ok(!await a.has('1 title chosen'), 'the titles stayed chosen')
  await a.press('Undo')
  await a.told('put back')
  await a.press('Reel 007 (2001)')
  await a.see('None yet. Look for some, or search with your own words.')
  await a.press('Leave with no match')
  await a.see('Reel 007 left with no match')
  await a.page.until(`document.querySelectorAll('.mx-item').length === 0`, 40000, 'the title to leave the list')
  same((await asked('GET', '/match/queue?state=none')).rows.map((r) => r.title), ['Reel 007'], 'left alone')
  // U takes it back.
  await a.page.eval('document.activeElement?.blur()')
  await key('u')
  await a.told('1 change put back')
  await a.page.until(`document.querySelectorAll('.mx-item').length === 1`, 40000, 'the title to come back')
  // And L leaves the highlighted title.
  if (!await a.has('None yet.')) await a.press('Reel 007 (2001)')
  await a.page.eval('document.activeElement?.blur()')
  await key('l')
  await a.see('Reel 007 left with no match')
  await a.press('Left alone')
  await a.page.until(`location.search.includes('tab=none')`, 40000, 'the tab in the address')
  await a.see('Reel 007 (2001)')
  await a.press('History')
  const undo = (await a.buttons()).find((b) => b.startsWith('Undo ') && b.includes('Reel 007'))
  ok(undo, 'the change is not in the history: ' + JSON.stringify(await a.buttons()))
  await a.press(undo)
  await a.told('1 change put back')
  await a.see('Undone')
  same((await asked('GET', '/match/queue?state=none')).total, 0, 'still left alone')
  await a.press('Removed')
  await a.see('Nothing has been taken out')
  // A title taken out of its library is listed, and put back.
  const reel = (await asked('GET', '/match/queue?state=all&search=Reel%20008')).rows[0]
  await asked('DELETE', `/meta/${reel.target}/${reel.id}`)
  await a.go('/settings/matches?tab=removed')
  await a.press('Put Reel 008 back')
  await a.told('Reel 008 is back in its library')
  await a.see('Nothing has been taken out')
})

test('a library’s naming rules are tried on its files, saved and removed', async () => {
  const { libraries } = await asked('GET', '/libraries')
  const films = libraries.find((l) => l.name === 'Films').id
  await a.go('/settings/matches?tab=rules')
  await a.see('Choose a library first')
  await a.page.until(`[...(window.see?.field('Library')?.options || [])].some((o) => o.value === ${JSON.stringify(String(films))})`, 40000, 'the libraries to choose from')
  await a.choose('Library', String(films))
  await a.see('This library has no naming rules')
  await a.press('Add a rule')
  same(await a.page.eval(`window.see.button('Save the rules').disabled`), true, 'a rule with no pattern can be saved')
  await a.type('How the path reads', '{title} ({year})/{any}')
  await a.type('Add tags', 'attic, to sort')
  await a.choose('These are bonus features', 'trailer')
  await a.choose('Where to look', 'none')
  await a.press('Try them')
  await a.see('Nothing is changed by trying.')
  await a.see('Zebra Crossing (2020).mkv')
  same((await asked('GET', `/match/rules?library=${films}`)).rules.length, 0, 'trying saved them')
  await a.press('Save the rules')
  await a.told('Naming rules saved')
  await a.go(`/settings/matches?tab=rules&library=${films}`)
  await a.page.until(`window.see?.field('How the path reads')?.value === '{title} ({year})/{any}'`, 40000, 'the saved rule')
  const [rule] = (await asked('GET', `/match/rules?library=${films}`)).rules
  same([rule.lookup, rule.tags, rule.extra, rule.enabled], ['none', ['attic', 'to sort'], 'trailer', true], 'the rule as saved')
  await a.press('Remove rule 1')
  await a.press('Save the rules')
  await a.told('Naming rules saved')
  same((await asked('GET', `/match/rules?library=${films}`)).rules.length, 0, 'removed')
})

test('a show’s episodes are renumbered', async () => {
  const show = (await asked('GET', '/match/queue?state=all&search=Harbour')).rows.find((r) => r.target === 'show')
  ok(show, 'the show is not among the titles')
  await a.go('/settings/matches?tab=all&search=Harbour')
  await a.press(show.year ? `${show.title} (${show.year})` : show.title)
  await a.press('Renumber episodes')
  await a.see('Renumber ' + show.title)
  await a.type('Move its episodes by', '2')
  await a.press('Move')
  await a.press('Save the numbers')
  await a.told('3 episodes renumbered')
  same((await asked('GET', `/meta/show/${show.id}/episodes`)).rows.map((r) => r.episode).sort(), [3, 4, 5], 'the numbers kept')
})

test('in Arabic and Hebrew, scanned titles keep their order and show their start', async () => {
  ok(made.length === 5, 'the titles were never made')
  await lookedAt(['/', '/libraries', ...made])
  await lookedAt(['/', '/libraries', '/settings/matches?tab=all', ...made])
})

test('a server that can’t be reached is tried again every five seconds', async () => {
  await a.page.send('Network.enable')
  await a.page.send('Network.setBlockedURLs', { urls: ['*/api/*'] })
  await a.go('/')
  await a.see('Can’t reach your server.')
  ok(await a.offers('Try again'), 'no Try again')
  await a.page.send('Network.setBlockedURLs', { urls: [] })
  await a.gone('Can’t reach your server.', 9000)
})

const only = option('--only'), shots = option('--shots')
let failed = 0, inRow = 0
for (const { name, run } of tests) {
  if (only && !new RegExp(only).test(name)) continue
  try { await run(); inRow = 0; console.log(`ok   ${name}`) } catch (e) {
    failed++; inRow++
    console.error(`FAIL ${name}\n     ${e.message.split('\n')[0]}\n     the page says: ${await a.page.eval('window.see.text().slice(-500)').catch(() => '?')}`)
    if (shots) { mkdirSync(shots, { recursive: true }); const picture = await a.page.shot().catch(() => null); if (picture) writeFileSync(join(shots, `${tests.findIndex((x) => x.name === name)}.png`), picture); else console.error('     (the browser could not take a picture of it)') }
    // Each goes on from the one before, so after three in a row there is nothing more to learn.
    if (inRow === 3) { console.error('stopped: three in a row failed'); break }
  }
}
const broke = a.page.logs.filter((l) => l.startsWith('exception') || (l.startsWith('error') && !l.includes('frame did not load')))
if (broke.length) { failed++; console.error([...new Set(broke)].slice(0, 5).join('\n')) }
for (const x of browsers) await x.close()
stop()
console.log(failed ? `${failed} failed` : `The app did ${tests.length} things people do, on the real server.`)
process.exit(failed ? 1 : 0)
