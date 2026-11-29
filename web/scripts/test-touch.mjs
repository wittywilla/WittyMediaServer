// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The players under a finger, in a headless browser the size of a phone, with real touch events (not clicks) on a
// running test server that has a film and, for the live TV part, a channel. No window opens. It fails:
// - a tap on the picture that pauses (the film, or a live channel), wherever on the picture it lands: the middle,
//   where the phone's Play button sits once the controls are up, and the top corner, where Back sits;
// - a tap on a faded picture that doesn't bring the controls, or a tap with the controls up that doesn't put them away;
// - a tap on the Play button that doesn't pause, or controls that fade while the picture is paused;
// - a mouse click on the picture that doesn't pause and play, as it always has.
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

try {
  await finger('film', `${server}/play/${item}`)
  if (channel) await finger('live', `${server}/tv/watch/${channel}`)
  else console.log('skip live TV: no channel on this server (set WMS_CHANNEL)')
} catch (e) {
  check(false, String(e.message || e))
  await shot('touch-failed.png').catch(() => {})
  console.log(page.logs.slice(-15).join('\n'))
}
browser.close()
console.log(faults.length ? `\n${faults.length} fault(s)` : '\nall good')
process.exit(faults.length ? 1 : 0)
