// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The codec matrix against a running server: every kind of video in its libraries, one title of each, played
// in a real browser in normal playback, as a programme on a channel, and as the commercial in a channel's
// break, with pass or fail and what the player saw. It changes nothing but channels of its own, which it
// removes when it ends; the media is only read. See README.md.
//
//   WMS_SERVER=http://127.0.0.1:9797 WMS_TOKEN=…                node scripts/codec-matrix/codec-matrix.mjs
//   WMS_SERVER=… WMS_USER=owner WMS_PASSWORD=…  node scripts/codec-matrix/codec-matrix.mjs --library "Codec samples" --browser firefox
//
// Options: --library NAME (repeatable; default every video library), --modes normal,programme,break,
// --browser chrome|firefox (default chrome: WV_BROWSER or the usual places), --seconds N (watch time per check),
// --max N (at most N kinds), --out results.json. The exit status is 1 when anything failed.
import { launch as launchChromium } from '../../web/scripts/cdp.mjs'
import { launch as launchFirefox } from './firefox.mjs'
import { writeFileSync } from 'node:fs'

const args = process.argv.slice(2)
const opt = (name, def) => { const i = args.indexOf('--' + name); return i >= 0 ? args[i + 1] : def }
const libsWanted = args.flatMap((a, i) => (a === '--library' ? [args[i + 1]] : []))
const modes = opt('modes', 'normal,programme,break').split(',')
const browserName = opt('browser', 'chrome')
const watchSec = Number(opt('seconds', '30'))
const maxKinds = Number(opt('max', '999'))
const outPath = opt('out', '')
const server = (process.env.WMS_SERVER || '').replace(/\/$/, '')
if (!server) { console.error('set WMS_SERVER (and WMS_TOKEN, or WMS_USER and WMS_PASSWORD)'); process.exit(2) }
const wait = (ms) => new Promise((r) => setTimeout(r, ms))

let token = process.env.WMS_TOKEN || ''
async function api(method, path, body) {
  const r = await fetch(server + '/api' + path, { method, headers: { ...(token ? { Authorization: 'Bearer ' + token } : {}), ...(body ? { 'Content-Type': 'application/json' } : {}) }, body: body ? JSON.stringify(body) : undefined })
  const text = await r.text()
  let data = null
  try { data = text ? JSON.parse(text) : null } catch { data = text }
  if (!r.ok) throw new Error(`${method} ${path}: ${r.status} ${typeof data === 'object' && data ? data.error || '' : text}`.slice(0, 300))
  return data
}
if (!token) {
  if (!process.env.WMS_USER || !process.env.WMS_PASSWORD) { console.error('set WMS_TOKEN, or WMS_USER and WMS_PASSWORD'); process.exit(2) }
  token = (await api('POST', '/login', { name: process.env.WMS_USER, password: process.env.WMS_PASSWORD, device: 'codec-matrix' })).token
}
const list = (x) => (Array.isArray(x) ? x : x?.items || x?.libraries || [])

// The kinds: one title for each mix of container, picture codec, size, sound and length the server knows.
const libraries = list(await api('GET', '/libraries')).filter((l) => (libsWanted.length ? libsWanted.includes(l.name) : ['movies', 'shows', 'anime', 'videos', 'commercials', 'musicvideos'].includes(l.type)))
if (!libraries.length) { console.error('no such library'); process.exit(2) }
const kinds = new Map()
for (const lib of libraries) {
  for (const it of list(await api('GET', `/items?limit=5000&library=${lib.id}`))) {
    if (it.kind !== 'video' || !it.runtimeSec) continue
    let audio = 'none'
    try {
      const info = await api('GET', `/items/${it.id}/play`)
      const a = (info.audio || [])[info.audioIndex || 0]
      if (a) audio = `${a.codec} ${a.channels || ''}ch`
    } catch { /* no details: grouped as none */ }
    const size = it.height >= 1500 ? '4K' : it.height >= 1000 ? '1080' : it.height >= 700 ? '720' : 'SD'
    const key = [it.container, it.videoCodec, size, audio, it.runtimeSec < 120 ? 'short' : 'long'].join(' · ')
    const have = kinds.get(key)
    if (!have || it.runtimeSec < have.item.runtimeSec) kinds.set(key, { key, item: it, lib, count: (have?.count || 0) + 1 })
    else have.count++
  }
}
const picked = [...kinds.values()].sort((a, b) => b.count - a.count).slice(0, maxKinds)
console.log(`${picked.length} kinds of video in ${libraries.map((l) => l.name).join(', ')}`)

// Channels of its own: the title as the only programme, and the title as the commercial between runs of a
// host (the shortest long video), with a break every 5 minutes.
const host = [...kinds.values()].map((k) => k.item).filter((i) => i.runtimeSec >= 60).sort((a, b) => a.runtimeSec - b.runtimeSec)[0]
const made = []
const cleanup = async () => { for (const id of made.splice(0)) await api('DELETE', `/channels/${id}`).catch(() => {}) }
process.on('SIGINT', async () => { await cleanup(); process.exit(130) })
const channelFor = async (k, mode) => {
  const n = String(9000 + made.length)
  if (mode === 'programme') {
    if (k.item.runtimeSec < 30) return null // a channel never schedules something this short as a programme
    const c = await api('POST', '/channels', { number: n, name: `Codec matrix ${n}`, enabled: true, definition: { mode: 'simple', rules: { items: [k.item.id] }, order: { mode: 'sequential' }, filler: {} } })
    made.push(c.id); return c
  }
  if (!host || k.lib.type !== 'commercials') {
    // Breaks come from commercials libraries: the title plays as the programme a break follows instead.
    if (!host) return null
    const c = await api('POST', '/channels', { number: n, name: `Codec matrix ${n}`, enabled: true, definition: { mode: 'simple', rules: { items: [host.id, k.item.id] }, order: { mode: 'sequential' }, filler: {} } })
    made.push(c.id); return c
  }
  const c = await api('POST', '/channels', { number: n, name: `Codec matrix ${n}`, enabled: true,
    definition: { mode: 'simple', rules: { items: [host.id] }, order: { mode: 'sequential' }, filler: { between: 1, commercials: [{ library: k.lib.id, only: true, items: [k.item.id] }] } } })
  made.push(c.id); return c
}

// What the player shows, each second: the clock, frames, size, sound decoded, and a small picture signature.
const SAMPLE = `(() => {
  const v = [...document.querySelectorAll('video')].sort((a, b) => (b.videoWidth * b.videoHeight) - (a.videoWidth * a.videoHeight))[0]
  const alert = [...document.querySelectorAll('[role=alert]')].map((e) => e.textContent.trim()).filter(Boolean).join(' | ').slice(0, 200)
  if (!v) return { none: true, alert }
  let sig = ''
  try { const c = window.__c || (window.__c = document.createElement('canvas')); c.width = 16; c.height = 9; const cx = c.getContext('2d', { willReadFrequently: true }); cx.drawImage(v, 0, 0, 16, 9); const d = cx.getImageData(0, 0, 16, 9).data; let s = 0; for (let i = 0; i < d.length; i += 4) s = (s * 31 + (d[i] >> 3) + (d[i + 1] >> 3) * 7) >>> 0; sig = s.toString(36) } catch { sig = 'x' }
  const q = v.getVideoPlaybackQuality ? v.getVideoPlaybackQuality() : {}
  return { t: +v.currentTime.toFixed(2), rs: v.readyState, p: v.paused, e: v.ended, d: isFinite(v.duration) ? v.duration : -1, w: v.videoWidth, h: v.videoHeight, fr: q.totalVideoFrames, err: v.error && v.error.code, sig, alert, held: !!document.querySelector('canvas[data-held]') }
})()`

function verdict(mode, s) {
  const ok = s.filter((x) => !x.none)
  const why = []
  const first = ok.findIndex((x) => x.t > 0.2 && x.rs >= 2)
  if (first < 0) return { pass: false, why: ['never started'] }
  let run = ok.slice(first)
  const end = mode === 'normal' ? run.findIndex((x) => x.e || (x.d > 0 && x.t >= x.d - 0.6)) : -1
  if (end >= 0) run = run.slice(0, end + 1)
  const last = run.at(-1)
  if (last.err) why.push('media error ' + last.err)
  let stuck = 0, cur = 0, black = 0, curB = 0
  for (let i = 1; i < run.length; i++) {
    if (Math.abs(run[i].t - run[i - 1].t) < 0.05 && !run[i].p) cur++; else cur = 0
    stuck = Math.max(stuck, cur)
    if ((run[i].rs < 2 || !run[i].w) && !run[i].held) curB++; else curB = 0
    black = Math.max(black, curB)
  }
  if (stuck >= 3) why.push(`stood still ${stuck} s`)
  if (black >= 1) why.push(`black ${black} s`)
  // A picture standing still while the clock runs (the open-GOP freeze): frames counted but none new.
  let held = 0; cur = 0
  for (let i = 1; i < run.length; i++) { if (run[i].sig === run[i - 1].sig && run[i].fr === run[i - 1].fr && run[i].t - run[i - 1].t > 0.5) cur++; else cur = 0; held = Math.max(held, cur) }
  if (held >= 3) why.push(`picture held ${held} s while the sound went on`)
  if (ok.some((x) => /error|can.t|couldn.t/i.test(x.alert || ''))) why.push('on screen: ' + ok.find((x) => /error|can.t|couldn.t/i.test(x.alert || '')).alert)
  return { pass: why.length === 0, why, startSec: first }
}

const browser = browserName === 'firefox' ? await launchFirefox() : await launchChromium({ software: false })
const page = await browser.open(server + '/legal')
await page.eval(`localStorage.setItem('wms.token', ${JSON.stringify(token)}); localStorage.setItem('wms.tvmode', '0')`)
const results = []
try {
  for (const k of picked) {
    for (const mode of modes) {
      const rec = { kind: k.key, files: k.count, title: k.item.title, item: k.item.id, mode, browser: browserName }
      let target = `/play/${k.item.id}?start=0`
      if (mode !== 'normal') {
        const c = await channelFor(k, mode).catch((e) => { rec.why = [e.message]; return null })
        if (!c) { rec.pass = null; rec.why = rec.why || ['not applicable']; results.push(rec); console.log(`n/a  ${mode.padEnd(9)} ${k.key}`); continue }
        target = `/tv/watch/lib-${c.id}`
      }
      const samples = []
      await page.go(server + target)
      const secs = mode === 'break' ? Math.max(watchSec, 60) : watchSec
      for (let i = 0; i < secs; i++) { await wait(1000); samples.push(await page.eval(SAMPLE).catch(() => ({ none: true }))) }
      Object.assign(rec, verdict(mode === 'normal' ? 'normal' : 'live', samples))
      results.push(rec)
      console.log(`${rec.pass ? 'PASS' : 'FAIL'} ${mode.padEnd(9)} ${k.key}${rec.why?.length ? ' — ' + rec.why.join('; ') : ''}`)
      await page.go(server + '/legal')
      await wait(2000)
    }
  }
} finally {
  await cleanup()
  await browser.close()
}
const rows = ['| kind | files | ' + modes.join(' | ') + ' |', '|---|---|' + modes.map(() => '---|').join('')]
for (const k of picked) {
  rows.push(`| ${k.key} | ${k.count} | ` + modes.map((m) => { const r = results.find((x) => x.kind === k.key && x.mode === m); return !r ? '' : r.pass == null ? 'n/a' : r.pass ? 'pass' : 'FAIL: ' + r.why.join('; ') }).join(' | ') + ' |')
}
console.log('\n' + rows.join('\n'))
if (outPath) writeFileSync(outPath, JSON.stringify(results, null, 1))
process.exit(results.some((r) => r.pass === false) ? 1 : 0)
