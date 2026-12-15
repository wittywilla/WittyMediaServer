// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The players under a finger, in a headless browser the size of a phone, with real touch events (not clicks) on a
// running test server that has a film and, for the live TV part, a channel. No window opens. It fails:
// - a tap on the picture that pauses (the film, or a live channel), wherever on the picture it lands: the middle,
//   where the phone's Play button sits once the controls are up, and the top corner, where Back sits;
// - a tap on a faded picture that doesn't bring the controls, or a tap with the controls up that doesn't put them away;
// - a tap on the Play button that doesn't pause, or controls that fade while the picture is paused;
// - a mouse click on the picture that doesn't pause and play, as it always has;
// - a double tap on a side that doesn't skip ten seconds and leave a mark, or that also toggles the controls, goes full
//   screen, pauses, or (in the top corner) presses the Back button the first tap revealed; a third tap that doesn't add;
// - a bar that stays up for good after one of its buttons was pressed;
// - a drag along the timeline that seeks before the finger lifts, shows no time above the finger, lets the controls
//   fade under it, or doesn't land where it was let go;
// - a button under 48 px on the phone's bars, or anything outside the screen with the phone on its side;
// - an Options sheet that isn't at the bottom edge, that a tap outside or Back doesn't close, or that takes the
//   quality list with it; Back that leaves the player while something is open;
// - a turn of the phone that stops the film or loses the place; a long press that pauses or selects;
// - no title for the lock screen (Media Session);
// - WittyTV's guide on a phone that isn't a list of what's on, cuts a programme's name short, has rows under 48 px,
//   starts below the first screen, scrolls in a box inside the page, or shows keyboard keys; a guide bar that isn't one
//   line until its arrow opens Find and the time buttons; a channel that takes
//   more than two taps to start; a watch view whose banner sits on the bar, or with no channel buttons to hand;
// - with WMS_ALBUM: a music player with buttons under 48 px, a position bar that seeks while it is dragged or shows
//   no time above the finger, or Back that closes karaoke and the full player at once.
// It saves a picture of each state.
//
//   WMS_SERVER=http://touch.localhost:19894 WMS_TOKEN_FILE=token node scripts/test-touch.mjs out-folder
//   (or WMS_USER and WMS_PASSWORD; WMS_ITEM and WMS_CHANNEL name the film and the channel, else the first of each)
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
const { launch } = await import('./cdp.mjs')

const server = process.env.WMS_SERVER || 'http://127.0.0.1:19894'
// Node can't look up <name>.localhost; the browser can.
const direct = server.replace(/:\/\/[a-z0-9-]+\.localhost/, '://127.0.0.1').replace('://localhost', '://127.0.0.1')
const [out = '.'] = process.argv.slice(2)
mkdirSync(out, { recursive: true })
const wait = (ms) => new Promise((d) => setTimeout(d, ms))
const faults = []
const check = (ok, what) => { console.log((ok ? 'ok   ' : 'FAIL ') + what); if (!ok) faults.push(what) }

let token = process.env.WMS_TOKEN || (process.env.WMS_TOKEN_FILE ? readFileSync(process.env.WMS_TOKEN_FILE, 'utf8').trim() : '')
if (!token) {
  const j = await (await fetch(direct + '/api/login', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ name: process.env.WMS_USER || 'owner', password: process.env.WMS_PASSWORD }) })).json()
  token = j.token
  if (!token) { console.error('FAIL sign-in', j); process.exit(1) }
}
const api = async (path) => (await fetch(direct + '/api' + path, { headers: { Authorization: 'Bearer ' + token } })).json()

let item = process.env.WMS_ITEM
if (!item) {
  const lib = (await api('/libraries')).find((l) => l.type === 'movies' && l.itemCount > 0)
  const items = lib ? await api('/items?library=' + lib.id) : []
  item = String((items.items || items)[0]?.id || '')
}
if (!item) { console.error('FAIL no film on this server'); process.exit(1) }
let channel = process.env.WMS_CHANNEL
if (channel == null) {
  const guide = await api('/guide?list=1&lite=1&limit=50').catch(() => null)
  channel = (guide?.channels || []).find((c) => !c.encrypted)?.key || ''
}

const W = 390, H = 844
const browser = await launch({ software: true, width: W, height: H })
const page = await browser.open(server + '/')
await page.send('Emulation.setDeviceMetricsOverride', { width: W, height: H, deviceScaleFactor: 2, mobile: true })
await page.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 })
await page.send('Emulation.setFocusEmulationEnabled', { enabled: true })
await page.eval(`localStorage.setItem('wms.token', ${JSON.stringify(token)}); true`)
const shot = async (name) => { writeFileSync(join(out, name), await page.shot()); console.log('     picture ' + name) }

// A finger: down and up at one place, as a phone sends it. The browser makes the click itself.
const tap = async (x, y) => {
  await page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y }] })
  await wait(50)
  await page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] })
  await wait(350)
}
const mouseClick = async (x, y) => {
  await page.send('Emulation.setTouchEmulationEnabled', { enabled: false })
  await page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y, pointerType: 'mouse' })
  for (const type of ['mousePressed', 'mouseReleased']) await page.send('Input.dispatchMouseEvent', { type, x, y, button: 'left', clickCount: 1, pointerType: 'mouse' })
  await wait(350)
  await page.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 })
}
const state = () => page.eval(`(() => { const p = document.querySelector('.player'), v = p?.querySelector('video'); return { hidden: !!p?.classList.contains('controls-hidden'), paused: !!v?.paused, path: location.pathname } })()`)
const playing = `(() => { const v = document.querySelector('.player video'); return v && !v.paused && v.readyState >= 2 && v.currentTime > 0.3 })()`
const faded = `document.querySelector('.player')?.classList.contains('controls-hidden')`
const centreOf = (sel) => page.eval(`(() => { const r = document.querySelector(${JSON.stringify(sel)})?.getBoundingClientRect(); return r && r.width ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : null })()`)

async function finger(name, url) {
  await page.go(url)
  await page.until(playing, 90000, name + ' playing')
  // A short test film goes round again rather than end under the test.
  await page.eval(`document.querySelector('.player video').loop = true`)
  const path = (await state()).path
  // Where the phone's Play button sits once the controls are up: the tap that used to land on it.
  const play = await centreOf('.player .ctl .play')
  check(!!play, `${name}: the bar has a Play button`)
  const spots = { 'the middle of the picture': { x: W / 2, y: H / 2 }, 'where Play sits': play || { x: W / 2, y: H / 2 }, 'the top corner, where Back sits': { x: 28, y: 28 }, 'the top half': { x: W / 2, y: H * 0.3 } }
  for (const [where, at] of Object.entries(spots)) {
    await page.until(faded, 15000, name + ': the controls fading while it plays')
    if (where === 'the middle of the picture') await shot(`touch-${name}-1-faded.png`)
    await tap(at.x, at.y)
    const s = await state()
    check(!s.paused, `${name}: a tap on ${where} doesn't pause`)
    check(!s.hidden, `${name}: a tap on ${where} brings the controls`)
    check(s.path === path, `${name}: a tap on ${where} doesn't leave the player`)
    if (where === 'the middle of the picture') await shot(`touch-${name}-2-after-a-tap.png`)
    if (s.paused) await page.eval(`document.querySelector('.player video').play().catch(() => {}), true`)
    if (s.path !== path) { await page.go(url); await page.until(playing, 90000, name + ' playing again') }
  }
  // Up: a tap on the bare picture puts them away, still playing.
  await tap(W / 2, H * 0.3)
  let s = await state()
  check(s.hidden && !s.paused, `${name}: a tap with the controls up puts them away, and it plays on`)
  // The play button is what pauses, and a paused picture keeps its controls.
  if (s.hidden) await tap(W / 2, H * 0.3)
  const btn = await centreOf('.player .ctl .play')
  await tap(btn.x, btn.y)
  s = await state()
  check(s.paused, `${name}: a tap on the Play button pauses`)
  await wait(5500)
  check(!(await state()).hidden, `${name}: the controls stay while it is paused`)
  await tap(W / 2, H * 0.3)
  s = await state()
  check(s.paused && !s.hidden, `${name}: a tap on a paused picture changes nothing`)
  await shot(`touch-${name}-3-paused.png`)
  await tap(btn.x, btn.y)
  check(!(await state()).paused, `${name}: a tap on the Play button plays again`)
  // A mouse still pauses and plays with a click on the picture.
  await mouseClick(W / 2, H * 0.3)
  check((await state()).paused, `${name}: a mouse click on the picture pauses`)
  await mouseClick(W / 2, H * 0.3)
  check(!(await state()).paused, `${name}: and another plays`)
}

const drag = async (from, to, holdMs = 0) => {
  await page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [from] })
  for (let i = 1; i <= 8; i++) { await wait(30); await page.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: from.x + (to.x - from.x) * i / 8, y: from.y + (to.y - from.y) * i / 8 }] }) }
  await wait(holdMs)
}
const lift = async () => { await page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] }); await wait(400) }
const taps = async (x, y, n) => { for (let i = 0; i < n; i++) { await page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y }] }); await wait(30); await page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] }); await wait(110) } await wait(250) }
const clock = () => page.eval(`document.querySelector('.player video').currentTime`)
const has = (sel) => page.eval(`!!document.querySelector(${JSON.stringify(sel)})`)
const showControls = async () => { if ((await state()).hidden) { await tap(W / 2, H * 0.3); await wait(400) } }

// What a phone's player owes a finger beyond the single tap. film: a file with a length, so the timeline is tested too.
async function more(name, url, film) {
  await page.go(url)
  await page.until(playing, 90000, name + ' playing')
  await page.eval(`document.querySelector('.player video').loop = true`)
  const path = (await state()).path
  if (film) { await page.eval(`document.querySelector('.player video').currentTime = 120`); await wait(1500); await page.until(playing, 30000, name + ' playing at two minutes') }

  // A double tap on the right, with the controls faded.
  await page.until(faded, 15000, name + ': the controls fading')
  let before = await clock()
  await taps(W * 0.85, H * 0.3, 2)
  let mark = await page.eval(`document.querySelector('.skip-mark')?.textContent || ''`)
  await wait(1200)
  let s = await state(), after = await clock()
  if (film) check(after - before > 7 && after - before < 16, `${name}: a double tap on the right skips on ten seconds (${(after - before).toFixed(1)})`)
  check(/\+10/.test(mark), `${name}: the double tap leaves a mark that says +10 ("${mark}")`)
  check(s.hidden, `${name}: the controls are still faded after it`)
  check(!s.paused && s.path === path && !(await page.eval('!!document.fullscreenElement')), `${name}: it doesn't pause, leave or go full screen`)

  // On the left with the controls up, three taps: twenty seconds back, controls still up.
  await showControls()
  await wait(500)
  before = await clock()
  await taps(W * 0.12, H * 0.3, 3)
  mark = await page.eval(`document.querySelector('.skip-mark')?.textContent || ''`)
  if (film) await shot(`touch-${name}-4-double-tap.png`)
  await wait(1200)
  s = await state(); after = await clock()
  if (film) check(before - after > 14 && before - after < 24, `${name}: three taps on the left go back twenty seconds (${(before - after).toFixed(1)})`)
  check(/[−-]20/.test(mark), `${name}: the mark counts up to −20 ("${mark}")`)
  check(!s.hidden && !s.paused, `${name}: the controls are still up after it, and it plays on`)

  // A double tap in the top corner, faded: the first tap reveals Back, the second must not press it.
  await page.until(faded, 15000, name + ': the controls fading again')
  await taps(28, 28, 2)
  await wait(600)
  check((await state()).path === path, `${name}: a double tap in the top corner doesn't press Back`)

  // The bar fades again after one of its buttons was pressed.
  await showControls()
  const back10 = await centreOf('.player .ctl .step')
  await tap(back10.x, back10.y)
  await page.until(faded, 15000, name + ': fading after a press on the bar').catch(() => {})
  await wait(500)
  const op = await page.eval(`getComputedStyle(document.querySelector('.player .bottom')).opacity`)
  check(op === '0', `${name}: the bar fades again after one of its buttons was pressed (opacity ${op})`)

  // Sizes, upright.
  await showControls()
  const small = await page.eval(`[...document.querySelectorAll('.player .top button, .player .bottom button')].filter((b) => b.offsetParent && !b.closest('.popover, .psheet')).map((b) => { const r = b.getBoundingClientRect(); return { n: b.getAttribute('aria-label') || b.textContent.trim(), w: Math.round(r.width), h: Math.round(r.height) } }).filter((b) => b.w < 48 || b.h < 48)`)
  check(small.length === 0, `${name}: every button on the bars is 48 px or more ${JSON.stringify(small)}`)
  const seekH = await page.eval(`Math.round(document.querySelector('.player .seek')?.getBoundingClientRect().height || 0)`)
  check(seekH >= 44, `${name}: the timeline is ${seekH} px tall under a thumb`)

  if (film) {
    // The timeline: nothing moves until the finger lifts.
    await showControls()
    const r = await page.eval(`(() => { const r = document.querySelector('.player .seek').getBoundingClientRect(); return { x: r.left, y: r.top + r.height / 2, w: r.width } })()`)
    const dur = await page.eval(`document.querySelector('.player video').duration`)
    before = await clock()
    await drag({ x: r.x + r.w * 0.2, y: r.y }, { x: r.x + r.w * 0.7, y: r.y }, 5000)
    const mid = await clock()
    const tip = await page.eval(`document.querySelector('.player .seek-tip-time')?.textContent || ''`)
    s = await state()
    await shot(`touch-${name}-5-scrubbing.png`)
    check(Math.abs(mid - before) < 12, `${name}: dragging along the timeline doesn't seek before the finger lifts`)
    check(/\d:\d\d/.test(tip), `${name}: the time shows above the finger while dragging ("${tip}")`)
    check(!s.hidden, `${name}: the controls stay up through a five-second drag`)
    await lift()
    await wait(1200)
    after = await clock()
    check(Math.abs(after - dur * 0.7) < dur * 0.04 + 6, `${name}: it lands where the finger let go (${after.toFixed(0)} of ${dur.toFixed(0)} s)`)
  }

  // The Options sheet: from the bottom, closed by a tap outside, and by Back, without leaving the player.
  const openSheet = async () => { await showControls(); const o = await centreOf('.player .ctl-right [aria-haspopup="dialog"]'); await tap(o.x, o.y); await page.until(`document.querySelector('.psheet')`, 5000, name + ': the Options sheet'); await wait(400) }
  const rowOf = (word) => page.eval(`(() => { const b = [...document.querySelectorAll('.psheet-row')].find((r) => r.textContent.includes(${JSON.stringify(word)})); if (!b) return null; const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 } })()`)
  await openSheet()
  const sheet = await page.eval(`(() => { const r = document.querySelector('.psheet').getBoundingClientRect(); return { bottom: Math.round(r.bottom), top: Math.round(r.top) } })()`)
  check(Math.abs(sheet.bottom - H) <= 1 && sheet.top > 0, `${name}: the Options sheet sits at the bottom edge, inside the screen`)
  await shot(`touch-${name}-6-options.png`)
  await tap(W / 2, Math.max(20, sheet.top / 3))
  s = await state()
  check(!(await has('.psheet')) && !s.paused && s.path === path, `${name}: a tap outside closes the sheet and does nothing else`)
  await openSheet()
  await page.eval(`history.back()`)
  await wait(700)
  s = await state()
  check(!(await has('.psheet')) && s.path === path, `${name}: Back closes the sheet and stays in the player`)
  // The sheet hands over to the quality list, which Back closes too.
  await openSheet()
  const q = await rowOf('Quality')
  if (q) {
    await tap(q.x, q.y)
    await wait(900)
    check(await has('.qmenu'), `${name}: Quality opens from the sheet, and stays open`)
    const qr = await page.eval(`(() => { const r = document.querySelector('.qmenu')?.getBoundingClientRect(); return r ? { bottom: Math.round(r.bottom), top: Math.round(r.top) } : null })()`)
    check(!!qr && Math.abs(qr.bottom - H) <= 1 && qr.top >= 0, `${name}: the quality list is a sheet at the bottom edge`)
    await page.eval(`history.back()`)
    await wait(700)
    s = await state()
    check(!(await has('.qmenu')) && s.path === path, `${name}: Back closes the quality list and stays in the player`)
    await openSheet()
    const q2 = await rowOf('Quality')
    await tap(q2.x, q2.y)
    await wait(900)
    const top = await page.eval(`Math.round(document.querySelector('.qmenu')?.getBoundingClientRect().top || 200)`)
    await tap(W / 2, Math.max(20, top / 3))
    s = await state()
    check(!(await has('.qmenu')) && !s.paused && s.path === path, `${name}: a tap outside closes the quality list and does nothing else`)
  } else { await page.eval(`history.back()`); await wait(500); console.log(`     ${name}: no Quality row in the sheet`) }

  // A long press: nothing pauses, nothing is selected, no browser menu.
  await page.eval(`window.__ctx = null; window.addEventListener('contextmenu', (e) => { window.__ctx = e.defaultPrevented }, { once: true }); true`)
  await page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: W / 2, y: H * 0.3 }] })
  await wait(1100)
  await page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] })
  await wait(300)
  const lp = await page.eval(`({ sel: String(getSelection()), ctx: window.__ctx, us: getComputedStyle(document.querySelector('.player')).userSelect })`)
  check(!(await state()).paused && lp.sel === '' && lp.us === 'none' && lp.ctx !== false, `${name}: a long press pauses nothing, selects nothing, brings no browser menu ${JSON.stringify(lp)}`)

  // The lock screen has a title.
  const ms = await page.eval(`({ title: navigator.mediaSession?.metadata?.title || '', line: navigator.mediaSession?.metadata?.artist || '', art: navigator.mediaSession?.metadata?.artwork?.length || 0, state: navigator.mediaSession?.playbackState })`)
  check(!!ms.title && ms.state === 'playing', `${name}: the lock screen is told what plays ${JSON.stringify(ms)}`)

  // Turned on its side: it plays on, at the same place, with everything inside the screen.
  before = await clock()
  await page.send('Emulation.setDeviceMetricsOverride', { width: H, height: W, deviceScaleFactor: 2, mobile: true, screenOrientation: { type: 'landscapePrimary', angle: 90 } })
  await wait(1500)
  s = await state(); after = await clock()
  check(!s.paused && after >= before && after - before < 8 && s.path === path, `${name}: turning the phone keeps it playing at the same place`)
  if (s.hidden) { await tap(H / 2, W * 0.25); await wait(500) }
  const out = await page.eval(`[...document.querySelectorAll('.player .top button, .player .bottom button, .player .seek, .player .time')].filter((b) => b.offsetParent).map((b) => { const r = b.getBoundingClientRect(); return { n: b.getAttribute('aria-label') || b.className, l: Math.round(r.left), r: Math.round(r.right), t: Math.round(r.top), b: Math.round(r.bottom) } }).filter((b) => b.l < 0 || b.t < 0 || b.r > innerWidth || b.b > innerHeight)`)
  check(out.length === 0, `${name}: on its side, every control is inside the screen ${JSON.stringify(out)}`)
  await shot(`touch-${name}-7-on-its-side.png`)
  await page.send('Emulation.setDeviceMetricsOverride', { width: W, height: H, deviceScaleFactor: 2, mobile: true })
  await wait(800)
}

// WittyTV on a phone: the guide is a list a thumb can use, and two taps start a channel.
async function guide() {
  await page.go(`${server}/tv`)
  await page.until(`document.querySelector('.ctv-grid .ctv-cell')`, 60000, 'the guide with its channels')
  await wait(1500)
  const g = await page.eval(`(() => {
    const cells = [...document.querySelectorAll('.ctv-grid .ctv-cell')]
    const cut = cells.filter((c) => { const b = c.querySelector('b'); return b && (b.scrollHeight > b.clientHeight + 2 || b.scrollWidth > b.clientWidth + 2) }).map((c) => c.querySelector('b').textContent)
    const rows = [...document.querySelectorAll('.ctv-row')].map((r) => Math.round(r.getBoundingClientRect().height))
    const first = document.querySelector('.ctv-row')?.getBoundingClientRect()
    const nav = document.querySelector('nav.tabbar, .tabbar, [class*="tabbar"]')?.getBoundingClientRect()
    return { list: !!document.querySelector('.ctv-grid.list'), head: document.querySelector('.ctv-now-head')?.textContent || '', n: cells.length, cut, rows, firstBottom: Math.round(first?.bottom || 0), floor: Math.round(nav?.top || innerHeight),
      inner: getComputedStyle(document.querySelector('.ctv-rows')).overflowY, wide: document.documentElement.scrollWidth > innerWidth + 1, kbd: [...document.querySelectorAll('.ctv-dock kbd')].filter((k) => k.offsetParent).length }
  })()`)
  check(g.list && /On now/.test(g.head), `guide: on a phone it is a list of what's on now ("${g.head}")`)
  check(g.n > 0 && g.cut.length === 0, `guide: no programme's name is cut short ${JSON.stringify(g.cut)}`)
  check(g.rows.length > 0 && g.rows.every((h) => h >= 48), `guide: every row is a thumb high (${g.rows[0]} px)`)
  check(g.firstBottom > 0 && g.firstBottom <= g.floor, `guide: the first channel is on the first screen (its row ends at ${g.firstBottom} of ${g.floor})`)
  check(g.inner === 'visible' && !g.wide, `guide: the list scrolls with the page, not in a box, and nothing runs off the side`)
  check(g.kbd === 0, `guide: no keyboard keys shown on a touch screen`)
  await shot('touch-guide-1-list.png')
  // On a phone the bar is one line until its arrow opens Find and the time buttons. Whether it's open is kept with
  // the account, so an earlier run may have left it open: fold it first.
  const bar = () => page.eval(`(() => { const t = document.querySelector('.ctv-bar-time'); return { open: document.querySelector('.ctv-bar-more')?.getAttribute('aria-expanded') === 'true', time: !!(t && t.offsetParent && t.getBoundingClientRect().height > 0) } })()`)
  if ((await bar()).open) { const m = await centreOf('.ctv-bar-more'); if (m) { await tap(m.x, m.y); await wait(500) } }
  let b = await bar()
  check(!b.open && !b.time, `guide: on a phone the bar is one line, with the time buttons folded away`)
  const more = await centreOf('.ctv-bar-more')
  check(!!more, `guide: the bar has an arrow that opens more controls`)
  if (more) { await tap(more.x, more.y); await wait(500) }
  b = await bar()
  check(b.open && b.time, `guide: a tap on the arrow opens Find and the time buttons`)
  await shot('touch-guide-1b-bar-open.png')
  // Half an hour later: the list says when it is about.
  const later = await centreOf('[aria-label="Half an hour later"]')
  await page.eval(`document.querySelector('[aria-label="Half an hour later"]').scrollIntoView({ block: 'center' })`)
  const l2 = await centreOf('[aria-label="Half an hour later"]')
  await tap(l2.x, l2.y)
  await wait(800)
  const head2 = await page.eval(`document.querySelector('.ctv-now-head')?.textContent || ''`)
  check(/On at/.test(head2), `guide: half an hour later, the list says the time it shows ("${head2}")`)
  const nowBtn = await page.eval(`(() => { const b = [...document.querySelectorAll('.ctv-bar-time button')].find((x) => x.textContent.trim() === 'Now'); const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 } })()`)
  await tap(nowBtn.x, nowBtn.y)
  await wait(800)
  // Two taps start a channel: the first picks it, the second watches it.
  await page.eval(`document.querySelectorAll('.ctv-row')[1].scrollIntoView({ block: 'center' })`)
  await wait(400)
  const second = await page.eval(`(() => { const c = document.querySelectorAll('.ctv-row')[1].querySelector('.ctv-cell'); const r = c.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 } })()`)
  await tap(second.x, second.y)
  await wait(500)
  let at = await page.eval(`({ path: location.pathname, picked: document.querySelectorAll('.ctv-row')[1].querySelector('.ctv-cell').getAttribute('aria-selected') })`)
  check(at.path === '/tv' && at.picked === 'true', `guide: a tap picks the channel and stays in the guide`)
  const again = await page.eval(`(() => { const c = document.querySelectorAll('.ctv-row')[1].querySelector('.ctv-cell'); const r = c.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 } })()`)
  await tap(again.x, again.y)
  await page.until(`location.pathname.startsWith('/tv/watch/')`, 8000, 'the channel opening on the second tap').catch(() => {})
  at = await page.eval(`({ path: location.pathname })`)
  check(at.path.startsWith('/tv/watch/'), `guide: a second tap watches it (${at.path})`)
  // The watch view: banner above the bar, channel buttons a thumb can reach, no key hints.
  await page.until(playing, 90000, 'the channel playing')
  if ((await state()).hidden) { await tap(W / 2, H * 0.2); await wait(500) }
  const w = await page.eval(`(() => {
    const r = (s) => { const e = document.querySelector(s); if (!e || !e.offsetParent) return null; const b = e.getBoundingClientRect(); return { t: Math.round(b.top), b: Math.round(b.bottom), w: Math.round(b.width), h: Math.round(b.height) } }
    return { banner: r('.ctv-banner'), row: r('.player .ctl.compact .ctl-right'), up: r('.ctv-zap [aria-label="Channel up"]'), down: r('.ctv-zap [aria-label="Channel down"]'), kbd: [...document.querySelectorAll('.ctv-banner kbd')].filter((k) => k.offsetParent).length,
      title: Math.round(parseFloat(getComputedStyle(document.querySelector('.player .top h2')).fontSize)) }
  })()`)
  check(!w.banner || (w.row && w.banner.b <= w.row.t), `watch: the channel banner sits above the bar's buttons ${JSON.stringify({ banner: w.banner?.b, row: w.row?.t })}`)
  check(!!w.up && !!w.down && w.up.w >= 48 && w.up.h >= 48 && w.down.h >= 48, `watch: channel up and down are on the picture, 48 px each`)
  check(w.kbd === 0 && w.title <= 22, `watch: no keyboard key on the banner, and the title is the player's size (${w.title} px)`)
  await shot('touch-guide-2-watch.png')
  const was = (await state()).path
  const up = await centreOf('.ctv-zap [aria-label="Channel up"]')
  await tap(up.x, up.y)
  await page.until(`location.pathname.startsWith('/tv/watch/') && location.pathname !== ${JSON.stringify(was)}`, 8000, 'the next channel').catch(() => {})
  check((await state()).path !== was, `watch: one tap on Channel up changes the channel`)
  // Recordings and Sets (#926): the page fills the screen under the top bar, and its words name what to choose, not a
  // key to press: a phone has none.
  for (const [path, what] of [['/tv/recordings', 'Recordings'], ['/tv/sets', 'Sets']]) {
    await page.go(server + path)
    await page.until(`document.querySelector('.ctv-list-head h1')`, 20000, what)
    await wait(600)
    const m = await page.eval(`(() => { const p = document.querySelector('.ctv-page'); const c = document.querySelector('main.content'); const cs = getComputedStyle(c); return { gap: Math.round(c.getBoundingClientRect().bottom - parseFloat(cs.paddingBottom) - p.getBoundingClientRect().bottom), keys: (p.innerText.match(/press (?:[A-Z]|\[)(?![a-z])[^.]*/g) || []).join('; ') } })()`)
    check(m.gap <= 1, `${what}: the page reaches the foot of the screen (${m.gap} px short)`)
    check(!m.keys, `${what}: no keyboard keys in its words on a phone ${m.keys ? '("' + m.keys + '")' : ''}`)
    await shot(`touch-${what.toLowerCase()}.png`)
  }
  // A phone on its side (#932): the guide's bar and the top of its first channel are on the first screen, not a
  // screen down under the highlighted programme.
  await page.send('Emulation.setDeviceMetricsOverride', { width: H, height: W, deviceScaleFactor: 2, mobile: true })
  await page.go(server + '/tv')
  await page.until(`document.querySelector('.ctv-rows .ctv-row, .ctv-rows [role=row]')`, 20000, 'the guide on its side')
  await wait(1200)
  const side = await page.eval(`(() => { const b = (s) => document.querySelector(s)?.getBoundingClientRect(); const pg = b('.ctv-page'), bar = b('.ctv-bar'), row = b('.ctv-rows .ctv-row, .ctv-rows [role=row]'), hero = b('.ctv-hero'); return { page: Math.round(pg.bottom), bar: Math.round(bar.bottom), row: Math.round(row.top), hero: Math.round(hero.height), preview: !!document.querySelector('.ctv-hero .ctv-preview'), watch: !!document.querySelector('.ctv-hero-actions [data-tv-first], .ctv-hero-actions .ctv-btn.on') } })()`)
  check(side.bar <= side.page && side.row < side.page, `guide on its side: its bar and first channel are on the first screen ${JSON.stringify(side)}`)
  check(side.watch && !side.preview, `guide on its side: the programme keeps its Watch button, and no preview is tuned`)
  await shot('touch-guide-3-side.png')
  await page.send('Emulation.setDeviceMetricsOverride', { width: W, height: H, deviceScaleFactor: 2, mobile: true })
}

// The music player under a finger. WMS_ALBUM is an album page's path (/album/<library>?artist=…&album=…); without it
// this part is skipped, as the script can't know what music a server has.
async function music(albumPath) {
  // Held at the phone's width: a page wider than the screen would otherwise be laid out wider (#908).
  await page.send('Emulation.setDeviceMetricsOverride', { width: W, height: H, deviceScaleFactor: 2, mobile: false })
  await page.go(server + albumPath)
  await page.until(`document.querySelector('.mus-play.big, .track-list button[aria-label^="Play"]')`, 30000, 'the album')
  const audio = `[...document.querySelectorAll('audio')].find((a) => a.src)`
  const at = (sel) => page.eval(`(() => { const e = [...document.querySelectorAll(${JSON.stringify(sel)})].find((x) => x.offsetParent); if (!e) return null; const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, l: r.left, w: r.width, h: r.height } })()`)
  // The album's page is no wider than the phone, whatever its notes hold (#908).
  const wide = await page.eval(`document.documentElement.scrollWidth`)
  check(wide <= W + 1, `music: the album's page is as wide as the phone (${wide} of ${W})`)
  // A tap anywhere on a song's row plays it: on its words, which are no link under a finger, not only on its number.
  const row = await page.eval(`(() => { const r = document.querySelector('.mus-tr:not(.head)'); if (!r) return null; const w = (r.querySelector('.mus-tr-sub') || r.querySelector('.mus-tr-title')).getBoundingClientRect(); return { x: w.left + w.width / 2, y: w.top + w.height / 2, title: r.querySelector('.mus-tr-title').textContent, path: location.pathname + location.search } })()`)
  if (row) {
    await tap(row.x, row.y)
    await page.until(`${audio}?.currentTime > 0.3`, 30000, 'the song whose row was tapped').catch(() => {})
    const got = await page.eval(`({ t: ${audio}?.currentTime || 0, title: navigator.mediaSession?.metadata?.title || '', path: location.pathname + location.search })`)
    check(got.t > 0.3 && got.title === row.title, `music: a tap on a song's words plays it ("${got.title}", ${got.t.toFixed(1)} s)`)
    check(got.path === row.path, `music: and doesn't leave the album`)
  } else {
    const play = await at('.mus-play.big, .track-list button[aria-label^="Play"]')
    await tap(play.x, play.y)
  }
  await page.until(`${audio}?.currentTime > 0.3`, 30000, 'the music')
  const smallIn = (scope) => page.eval(`[...document.querySelectorAll(${JSON.stringify(scope + ' button')})].filter((b) => b.offsetParent).map((b) => { const r = b.getBoundingClientRect(); return { n: (b.getAttribute('aria-label') || b.textContent.trim()).slice(0, 24), w: Math.round(r.width), h: Math.round(r.height) } }).filter((b) => b.w < 48 || b.h < 48)`)
  let small = await smallIn('.audio-bar')
  check(small.length === 0, `music: every button on the mini player is 48 px or more ${JSON.stringify(small)}`)
  const open = await at('.audio-bar .phone-only, .audio-bar .ab-expand')
  await tap(open.x, open.y)
  await page.until(`document.querySelector('.np .mp-seek input')`, 8000, 'the full player')
  await wait(900)
  small = await smallIn('.np')
  check(small.length === 0, `music: every button on the full player is 48 px or more ${JSON.stringify(small)}`)
  const bar = await at('.np .mp-seek input')
  check(bar.h >= 44, `music: the position bar is ${Math.round(bar.h)} px tall under a thumb`)
  await shot('touch-music-1-full.png')
  // A drag: the song plays on where it was, a time follows the finger, and it seeks once, on release.
  const dur = await page.eval(`${audio}.duration`)
  const before = await page.eval(`${audio}.currentTime`)
  await page.eval(`window.__seeks = 0; ${audio}.addEventListener('seeking', () => { window.__seeks++ }); true`)
  await page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: bar.l + bar.w * 0.2, y: bar.y }] })
  for (let i = 1; i <= 8; i++) { await wait(60); await page.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: bar.l + bar.w * (0.2 + 0.4 * i / 8), y: bar.y }] }) }
  await wait(1500)
  const mid = await page.eval(`({ t: ${audio}.currentTime, seeks: window.__seeks, tip: document.querySelector('.mp-seek-tip')?.textContent || '' })`)
  await shot('touch-music-2-dragging.png')
  check(mid.seeks === 0 && mid.t - before < 6, `music: dragging the position bar doesn't seek before the finger lifts (${mid.seeks} seeks)`)
  check(/\d:\d\d/.test(mid.tip), `music: the time shows above the finger while dragging ("${mid.tip}")`)
  await page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] })
  await wait(1200)
  const after = await page.eval(`({ t: ${audio}.currentTime, seeks: window.__seeks, tip: !!document.querySelector('.mp-seek-tip') })`)
  check(after.seeks >= 1 && Math.abs(after.t - dur * 0.6) < dur * 0.08 + 4 && !after.tip, `music: it seeks once, to where the finger let go (${after.t.toFixed(0)} of ${dur.toFixed(0)} s)`)
  // Karaoke: Back leaves it for the full player, and Back again leaves the full player.
  const k = await page.eval(`(() => { const b = [...document.querySelectorAll('.np-chip')].find((x) => /Karaoke/.test(x.textContent)); if (!b) return null; b.scrollIntoView({ block: 'center' }); const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 } })()`)
  if (k) {
    await tap(k.x, k.y)
    await page.until(`document.querySelector('.kar')`, 8000, 'karaoke')
    await wait(600)
    await page.eval(`history.back()`); await wait(900)
    check(!(await page.eval(`!!document.querySelector('.kar')`)) && (await page.eval(`!!document.querySelector('.np')`)), `music: Back leaves karaoke for the full player`)
  } else console.log('     music: no Karaoke on this song')
  await page.eval(`history.back()`); await wait(900)
  check(!(await page.eval(`!!document.querySelector('.np')`)), `music: Back again closes the full player`)
  const ms = await page.eval(`({ title: navigator.mediaSession?.metadata?.title || '', artist: navigator.mediaSession?.metadata?.artist || '' })`)
  check(!!ms.title, `music: the lock screen is told what plays ${JSON.stringify(ms)}`)
  await page.send('Emulation.setDeviceMetricsOverride', { width: W, height: H, deviceScaleFactor: 2, mobile: true })
}

// TOUCH_PARTS=film,live,guide,music picks the parts to run; all of them when it isn't set.
const parts = (process.env.TOUCH_PARTS || 'film,live,guide,music').split(',')
try {
  if (parts.includes('film')) { await finger('film', `${server}/play/${item}`); await more('film', `${server}/play/${item}`, true) }
  if (!channel) console.log('skip live TV and the guide: no channel on this server (set WMS_CHANNEL)')
  if (channel && parts.includes('live')) { await finger('live', `${server}/tv/watch/${channel}`); await more('live', `${server}/tv/watch/${channel}`, false) }
  if (channel && parts.includes('guide')) await guide()
  if (parts.includes('music')) { if (process.env.WMS_ALBUM) await music(process.env.WMS_ALBUM); else console.log('skip the music player: set WMS_ALBUM to an album page') }
} catch (e) {
  check(false, String(e.message || e))
  await shot('touch-failed.png').catch(() => {})
  console.log(page.logs.slice(-15).join('\n'))
}
browser.close()
console.log(faults.length ? `\n${faults.length} fault(s)` : '\nall good')
process.exit(faults.length ? 1 : 0)
