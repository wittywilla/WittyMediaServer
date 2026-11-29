// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Karaoke's voice removal, in a headless browser, on a running test server whose music library has the album
// scripts/smoke/media.sh makes ("Smoke Singer", "Sing Along"): a "voice" at 1000 Hz in the middle of each song and
// "music" at 400 Hz (left) and 600 Hz (right), so the test can hear whether the voice is in or out. No window opens.
// It fails:
// - a voice that takes longer than the budget to drop after Karaoke is pressed (KARAOKE_BUDGET_MS, 1500 by default),
//   for a song with nothing made for it and for one whose separated parts are there;
// - a song that pauses, stalls, restarts or jumps when karaoke opens, when the separated parts take over from the
//   quick version, when the voice is changed, on a seek, or on a skip to the next song;
// - a voice that is still heard with Voice on Off, or isn't back with it on On; music that goes with the voice;
// - a screen that doesn't say which version is playing (Quick version, Separated) or where the voice stands (Off,
//   Guide, On, one of them chosen), or a V key that doesn't go round them;
// - a next song in the queue that isn't asked for until it plays;
// - separated parts beside a song that don't take over from the quick version, or take more than 15 s;
// - a mono song left silent, or one that doesn't say the quick version has nothing to take out;
// - a button under 48 px on karaoke's bar at a phone's size, or one outside the screen;
// - no way out in view once the controls have stepped aside;
// - in TV mode, arrows that change the voice as they pass along the bar, or can't reach Mix.
// The separator itself (Demucs, about 3 GB with PyTorch, wanting a graphics card) can't run here, so the time it takes
// to make the separated version isn't measured here: the script says so.
//
//   WMS_SERVER=http://karaoke.localhost:19857 WMS_USER=... WMS_PASSWORD=... node scripts/test-karaoke.mjs out-folder
import { mkdirSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
const { launch } = await import('./cdp.mjs')

const server = process.env.WMS_SERVER || 'http://127.0.0.1:19857'
// Node can't look up <name>.localhost; the browser can.
const direct = server.replace(/:\/\/[a-z0-9-]+\.localhost/, '://127.0.0.1').replace('://localhost', '://127.0.0.1')
const [out = '.'] = process.argv.slice(2)
mkdirSync(out, { recursive: true })
const BUDGET = Number(process.env.KARAOKE_BUDGET_MS) || 1500
const wait = (ms) => new Promise((d) => setTimeout(d, ms))
const faults = []
const check = (ok, what) => { console.log((ok ? 'ok   ' : 'FAIL ') + what); if (!ok) faults.push(what) }

const signIn = { name: process.env.WMS_USER || 'owner', password: process.env.WMS_PASSWORD }
const { token } = await (await fetch(direct + '/api/login', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(signIn) })).json()
if (!token) { console.error('FAIL sign-in'); process.exit(1) }
const api = async (path) => (await fetch(direct + '/api' + path, { headers: { Authorization: 'Bearer ' + token } })).json()
const lib = (await api('/libraries')).find((l) => l.type === 'music' && l.itemCount > 0)
if (!lib) { console.error('FAIL no music library on this server'); process.exit(1) }
// The scan may still be at work on a server only just set up: wait for the album's three songs.
for (let i = 0; ; i++) {
  const got = await api(`/items?libraryId=${lib.id}&kind=audio&limit=500`)
  if ((got.items || got).filter((it) => it.album === 'Sing Along').length >= 3) break
  if (i >= 90) { console.error('FAIL the album "Sing Along" (scripts/smoke/media.sh) is not in the music library'); process.exit(1) }
  await wait(1000)
}
const album = `${server}/album/${lib.id}?artist=${encodeURIComponent('Smoke Singer')}&album=${encodeURIComponent('Sing Along')}`

const AUDIO = `([...document.querySelectorAll('audio')].find((a) => a.src && !a.paused) || [...document.querySelectorAll('audio')].find((a) => a.src))`
// What can't be seen from outside: the sound going to the speakers (the graph's own analyser, the first made in its
// context), and everything the song's own element does that a listener would hear as a break.
const HOOKS = `
  window.__analysers = []
  const make = BaseAudioContext.prototype.createAnalyser
  BaseAudioContext.prototype.createAnalyser = function () { const n = make.call(this); window.__analysers.push(n); return n }
  // How loud a tone is in what's playing, in dB (averaged over a moment).
  window.__tone = async (hz) => {
    const a = window.__analysers[0]
    if (!a) return null
    const f = new Float32Array(a.frequencyBinCount)
    let sum = 0
    for (let i = 0; i < 8; i++) {
      a.getFloatFrequencyData(f)
      const bin = Math.round(hz / (a.context.sampleRate / a.fftSize))
      sum += Math.max(f[bin - 1], f[bin], f[bin + 1])
      await new Promise((d) => setTimeout(d, 60))
    }
    return Math.round(sum / 8)
  }
  window.__breaks = []
  window.__watch = () => {
    for (const a of document.querySelectorAll('audio')) {
      if (a.__watched) continue
      a.__watched = true
      for (const ev of ['pause', 'waiting', 'stalled', 'emptied', 'seeking']) a.addEventListener(ev, () => { if (!window.__expected) window.__breaks.push(ev + '@' + a.currentTime.toFixed(1)) })
    }
  }
`
const b = await launch({ width: 1366, height: 768, tmp: process.env.WMS_TMP })
const open = async (w, h, mobile) => {
  const p = await b.open()
  await p.send('Page.addScriptToEvaluateOnNewDocument', { source: HOOKS })
  await p.send('Emulation.setDeviceMetricsOverride', { width: w, height: h, deviceScaleFactor: 1, mobile })
  if (mobile) await p.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 })
  await p.go(server + '/')
  await p.eval(`fetch('/api/login', { method: 'POST', credentials: 'same-origin', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(${JSON.stringify(signIn)}) }).then((r) => r.json()).then((d) => { localStorage.setItem('wms.token', d.token); localStorage.setItem('wms.debug.karaoke', '1') })`)
  return p
}
const shot = async (p, name) => writeFileSync(join(out, name + '.png'), await p.shot())
// Plays a song of the album and opens the full player on it.
const play = async (p, n) => {
  await p.go(album)
  await p.until(`document.querySelectorAll('.mus-tr-play').length >= 3`, 40000, 'the album')
  await p.eval(`document.querySelectorAll('.mus-tr-play')[${n}].click()`)
  await p.until(`${AUDIO}?.currentTime > 1`, 40000, 'the music')
  await p.eval(`(document.querySelector('.ab-info') || document.querySelector('.ab-art')).click()`)
  await p.until(`document.querySelector('.np')`, 15000, 'the full player')
  await p.eval(`window.__watch()`)
}
// Presses Karaoke and answers how long the voice took to drop, in milliseconds (from the player's own log).
const openKaraoke = async (p) => {
  await p.eval(`(() => { window.__t0 = performance.now(); [...document.querySelectorAll('.np-chip')].find((b) => /Karaoke/.test(b.textContent)).click() })()`)
  await p.until(`(window.__wmsKaraoke || []).some((l) => /live set: open/.test(l))`, 15000, 'the quick version')
  return p.eval(`Math.round(parseFloat((window.__wmsKaraoke || []).find((l) => /live set: open/.test(l))) * 1000 - window.__t0)`)
}
const voice = (p) => p.eval(`document.querySelector('.kar-bar .kar-voice [role=radio][aria-checked=true]')?.textContent || ''`)
const version = (p) => p.eval(`document.querySelector('.kar-version b')?.textContent || ''`)
// Waits for the Voice choice to read as `word` (a busy machine draws late), and says whether it did.
const becomes = (p, word) => p.until(`document.querySelector('.kar-bar .kar-voice [role=radio][aria-checked=true]')?.textContent === ${JSON.stringify(word)}`, 4000, 'Voice ' + word).then(() => true, () => false)
const choose = (p, word) => p.eval(`[...document.querySelectorAll('.kar-bar .kar-voice [role=radio]')].find((r) => r.textContent === ${JSON.stringify(word)}).click()`)
// The voice and the music, as heard now: [1000 Hz, 400 Hz] in dB.
const heard = async (p) => { await wait(500); return [await p.eval(`window.__tone(1000)`), await p.eval(`window.__tone(400)`)] }
const steady = async (p, what) => {
  const a = await p.eval(`${AUDIO}.currentTime`)
  await wait(1200)
  const s = await p.eval(`JSON.stringify({ t: ${AUDIO}.currentTime, paused: ${AUDIO}.paused, breaks: window.__breaks })`).then(JSON.parse)
  check(!s.paused && s.t > a + 0.6 && s.breaks.length === 0, `${what}: the song plays on without a break${s.breaks.length ? ' (' + s.breaks.join(', ') + ')' : ''}`)
}
const times = {}

// ---- a song with nothing made for it: the quick version, at once
{
  const p = await open(1366, 768, false)
  try {
    await play(p, 0)
    const before = await p.eval(`${AUDIO}.currentTime`)
    times.quick = await openKaraoke(p)
    check(times.quick <= BUDGET, `nothing made for the song: the voice drops in ${times.quick} ms (budget ${BUDGET})`)
    const after = await p.eval(`${AUDIO}.currentTime`)
    check(after >= before && after < before + 5, 'opening karaoke keeps the song where it was')
    await steady(p, 'the quick version')
    check(['Quick version', 'Separated'].includes(await version(p)), 'the screen says which version is playing')
    check((await voice(p)) === 'Off', 'Voice starts on Off, and says so')
    let [v, m] = await heard(p)
    check(v !== null && m - v >= 25, `Voice Off: the voice is out and the music isn't (voice ${v} dB, music ${m} dB)`)
    await shot(p, 'quick-off')
    await choose(p, 'On')
    ;[v, m] = await heard(p)
    check(Math.abs(m - v) <= 6 && (await voice(p)) === 'On', `Voice On: the voice is back (voice ${v} dB, music ${m} dB)`)
    await choose(p, 'Guide')
    ;[v, m] = await heard(p)
    check(m - v >= 8 && m - v <= 22 && (await voice(p)) === 'Guide', `Voice Guide: the voice is quiet, not gone (voice ${v} dB, music ${m} dB)`)
    await p.eval(`document.querySelector('.kar').focus()`)
    await p.key('v')
    check(await becomes(p, 'On'), 'V goes from Guide to On')
    await p.key('v')
    check(await becomes(p, 'Off'), 'V goes from On to Off')
    await steady(p, 'changing the voice')
    // An evening of karaoke is a queue: the song after this one is asked for now, so it's ready when its turn comes.
    const ahead = await p.until(`new Set(performance.getEntriesByType('resource').map((e) => e.name).filter((n) => n.includes('/karaoke/prepare?quick=0'))).size >= 2`, 15000, 'the next song asked for').then(() => true, () => false)
    check(ahead, 'the next song in the queue is asked for ahead of its turn')
    // A seek is the listener's own break, and nothing more than that.
    await p.eval(`(() => { window.__expected = true; ${AUDIO}.currentTime = 20; setTimeout(() => { window.__expected = false }, 1500) })()`)
    await wait(2000)
    ;[v, m] = await heard(p)
    check(m - v >= 25, `after a seek the voice is still out (voice ${v} dB, music ${m} dB)`)
    await steady(p, 'after a seek')
    // The way out stays in view when the rest of the top row steps aside.
    await wait(4500)
    const leave = await p.eval(`(() => { const b = document.querySelector('.kar-leave'); const idle = document.querySelector('.kar').classList.contains('kar-idle'); return idle + ' ' + getComputedStyle(b).opacity })()`)
    check(/^true 0\.[3-9]/.test(leave) || /^true 1/.test(leave), `the close button stays in view when the controls step aside (${leave})`)
    // On to the next song, which has its separated parts beside it: the quick version carries it until they're loaded.
    await p.eval(`(() => { window.__expected = true; window.__n = (window.__wmsKaraoke || []).length; ${AUDIO}.currentTime = ${AUDIO}.duration - 1.5; setTimeout(() => { window.__expected = false }, 1200) })()`)
    await p.until(`(window.__wmsKaraoke || []).slice(window.__n).some((l) => /decoded set: open|streamed set: open/.test(l))`, 30000, 'the next song\'s separated parts')
    await wait(800)
    check((await version(p)) === 'Separated', 'the next song in the queue changes over to its separated parts')
    ;[v, m] = await heard(p)
    check(m - v >= 25, `and its voice is out (voice ${v} dB, music ${m} dB)`)
    const errors = p.logs.filter((l) => /^(error|exception)/.test(l))
    check(errors.length === 0, 'no errors on the page' + (errors.length ? ': ' + errors.slice(0, 3).join(' | ') : ''))
  } catch (e) { check(false, 'the quick version: ' + e); await shot(p, 'quick-failed') }
  p.close()
}

// ---- a song whose separated parts are there: the quick version at once, then the parts, with no break
{
  const p = await open(1366, 768, false)
  try {
    await play(p, 1)
    times.quickBeforeParts = await openKaraoke(p)
    check(times.quickBeforeParts <= BUDGET, `separated parts there: the voice drops in ${times.quickBeforeParts} ms (budget ${BUDGET})`)
    await p.until(`(window.__wmsKaraoke || []).some((l) => /decoded set: open|streamed set: open/.test(l))`, 15000, 'the separated parts taking over')
    times.separated = await p.eval(`Math.round(parseFloat((window.__wmsKaraoke || []).find((l) => /decoded set: open|streamed set: open/.test(l))) * 1000 - window.__t0)`)
    check(times.separated <= 15000, `the separated parts take over in ${times.separated} ms`)
    await wait(600)
    check((await version(p)) === 'Separated', 'the screen says Separated')
    await steady(p, 'the change to the separated parts')
    let [v, m] = await heard(p)
    check(m - v >= 25, `Voice Off with separated parts: the voice is out (voice ${v} dB, music ${m} dB)`)
    await choose(p, 'On')
    ;[v, m] = await heard(p)
    check(Math.abs(m - v) <= 6, `Voice On with separated parts: the voice is back (voice ${v} dB, music ${m} dB)`)
    await p.eval(`document.querySelector('.kar-mix-btn').click()`)
    await p.until(`document.querySelector('.kar-mixp')`, 5000, 'the Mix')
    const mix = await p.eval(`JSON.stringify({ voice: document.querySelector('.kar-mixp .kar-voice [aria-checked=true]')?.textContent, note: document.querySelector('.kar-mix-note')?.textContent, rows: [...document.querySelectorAll('.kar-mixp .kar-level span:first-child')].map((e) => e.textContent) })`).then(JSON.parse)
    check(mix.voice === 'On' && /Separated version/.test(mix.note || '') && mix.rows.join() === 'Voice,Background Music,Track', `the Mix has the same Voice choice, the three levels and says the version (${JSON.stringify(mix)})`)
    await shot(p, 'separated-mix')
  } catch (e) { check(false, 'separated parts: ' + e); await shot(p, 'separated-failed') }
  p.close()
}

// ---- a mono song: nothing for the quick version to take out, said plainly, and never silence
{
  const p = await open(1366, 768, false)
  try {
    await play(p, 2)
    await openKaraoke(p)
    // (A server with a separator installed separates it properly instead, and that's right too.)
    await p.until(`(window.__wmsKaraoke || []).some((l) => /nothing between the sides|decoded set: open|streamed set: open/.test(l))`, 20000, 'the quick version finding nothing to take out')
    await wait(600)
    if ((await version(p)) === 'Separated') console.log('skip a mono song with the quick version: this server has a separator, and separated it')
    else {
      const [v] = await heard(p)
      check(v !== null && v > -60, `a mono song is still heard (${v} dB)`)
      await p.eval(`document.querySelector('.kar-mix-btn').click()`)
      await p.until(`document.querySelector('.kar-mixp')`, 5000, 'the Mix')
      const note = await p.eval(`document.querySelector('.kar-mix-note')?.textContent || ''`)
      check(/same on both sides/.test(note), `and the Mix says why the voice is still there (${note})`)
    }
    await shot(p, 'mono')
  } catch (e) { check(false, 'a mono song: ' + e); await shot(p, 'mono-failed') }
  p.close()
}

// ---- at a phone's size, under a finger: every button on the bar is big enough and on the screen
for (const [name, w, h] of [['phone', 390, 844], ['phone-landscape', 844, 390]]) {
  const p = await open(w, h, true)
  try {
    await play(p, 0)
    await openKaraoke(p)
    await wait(600)
    const bar = await p.eval(`JSON.stringify([...document.querySelectorAll('.kar-bar button, .kar-leave')].filter((e) => e.getClientRects().length).map((e) => { const r = e.getBoundingClientRect(); return { name: (e.getAttribute('aria-label') || e.textContent).trim(), w: Math.round(r.width), h: Math.round(r.height), off: r.left < 0 || r.top < 0 || r.right > innerWidth || r.bottom > innerHeight } }))`).then(JSON.parse)
    const small = bar.filter((c) => c.w < 44 || c.h < 44), off = bar.filter((c) => c.off)
    check(bar.length >= 7 && small.length === 0, `${name}: karaoke's buttons are 44 px or more` + (small.length ? ': ' + small.map((c) => `${c.name} ${c.w}x${c.h}`).join(', ') : ''))
    check(off.length === 0, `${name}: nothing is outside the screen` + (off.length ? ': ' + off.map((c) => c.name).join(', ') : ''))
    check((await voice(p)) === 'Off' && ['Quick version', 'Separated'].includes(await version(p)), `${name}: the voice and the version are said on the first screen`)
    await shot(p, name)
  } catch (e) { check(false, name + ': ' + e); await shot(p, name + '-failed') }
  p.close()
}

// ---- with a remote only (TV mode): the arrows go along the bar to Mix without changing the voice on the way
{
  const p = await open(1920, 1080, false)
  try {
    await p.go(album + '&tv=1')
    await p.until(`document.querySelectorAll('.mus-tr-play').length >= 3`, 40000, 'the album')
    await p.eval(`document.querySelectorAll('.mus-tr-play')[0].click()`)
    await p.until(`${AUDIO}?.currentTime > 1`, 40000, 'the music')
    await p.eval(`(document.querySelector('.ab-info') || document.querySelector('.ab-art')).click()`)
    await p.until(`document.querySelector('.np')`, 15000, 'the full player')
    await openKaraoke(p)
    await wait(800)
    const seen = []
    for (const key of ['ArrowDown', 'ArrowDown', ...Array(7).fill('ArrowRight')]) {
      await p.key(key)
      await wait(300)
      seen.push(await p.eval(`(document.activeElement.getAttribute('aria-label') || document.activeElement.textContent || '').trim().slice(0, 24)`))
    }
    check(seen.includes('Guide') && seen.includes('Mix'), `a remote's arrows reach each Voice choice and Mix (${seen.join(' > ')})`)
    check((await voice(p)) === 'Off', 'and passing over the Voice choices changes nothing')
    await p.eval(`document.querySelector('.kar-leave').focus()`)
    check(await p.eval(`getComputedStyle(document.querySelector('.kar-leave')).opacity === '1'`), 'the close button can be reached and shows when it is')
  } catch (e) { check(false, 'TV mode: ' + e); await shot(p, 'tv-failed') }
  p.close()
}

console.log('skip the separator: Demucs (about 3 GB with PyTorch) isn\'t installed where this runs, so how long a separated version takes to make isn\'t measured here')
console.log('times, ms: ' + JSON.stringify(times))
writeFileSync(join(out, 'karaoke.json'), JSON.stringify({ times, budget: BUDGET, faults }, null, 1))
await b.close()
if (faults.length) { console.error(`${faults.length} failed`); process.exit(1) }
console.log('karaoke: all passed')
process.exit(0)
