// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The live A/V suite's meter (README.md), put in every page before the page's own scripts. It watches each <video>
// the page makes and records, on the page's clock (performance.now(), ms), what a viewer sees and hears:
//  - every picture the browser shows (requestVideoFrameCallback: the compositor's own list of presented frames): when,
//    how bright the middle is (the test card flashes there), and how much the picture changed from the one before
//    (a picture shown again, or encoded again unchanged, changes by a few levels; a moving one by tens);
//  - the sound the element plays, through Web Audio to a silent output: when each beep starts, at the moment it
//    comes out (getOutputTimestamp), and when any sound starts after silence;
//  - every 250 ms: the clock, readiness, muted, rate, what is buffered (each SourceBuffer too), dropped frames;
//  - every seek, change of rate and of muted, with the code that made it, and the media element's events.
// Nothing here changes what the page does: the sound and pictures are only read.
(() => {
  if (window.__tm) return
  const tm = (window.__tm = { frames: [], beeps: [], sound: [], samples: [], ev: [], sbs: [], marks: [] })
  const P = HTMLMediaElement.prototype
  const who = () => (new Error().stack || '').split('\n').slice(3, 5).map((l) => l.trim()).join(' < ')
  const ct = Object.getOwnPropertyDescriptor(P, 'currentTime')
  const pr = Object.getOwnPropertyDescriptor(P, 'playbackRate')
  const mu = Object.getOwnPropertyDescriptor(P, 'muted')
  const note = (kind, extra) => tm.ev.push({ at: performance.now(), kind, ...extra })
  Object.defineProperty(P, 'currentTime', { get() { return ct.get.call(this) }, set(v) { note('seek', { from: ct.get.call(this), to: +v, by: who() }); ct.set.call(this, v) }, configurable: true })
  Object.defineProperty(P, 'playbackRate', { get() { return pr.get.call(this) }, set(v) { if (+v !== pr.get.call(this)) note('rate', { to: +v, by: who() }); pr.set.call(this, v) }, configurable: true })
  Object.defineProperty(P, 'muted', { get() { return mu.get.call(this) }, set(v) { if (!!v !== mu.get.call(this)) note('muted', { to: !!v, by: who() }); mu.set.call(this, v) }, configurable: true })
  if (window.MediaSource) {
    const addSB = MediaSource.prototype.addSourceBuffer
    MediaSource.prototype.addSourceBuffer = function (type) { const sb = addSB.call(this, type); tm.sbs.push({ type, sb, ms: this }); note('sourcebuffer', { type }); return sb }
  }
  for (const k of ['waiting', 'playing', 'play', 'pause', 'seeking', 'seeked', 'canplay', 'loadeddata', 'stalled', 'emptied']) {
    document.addEventListener(k, (e) => { if (e.target instanceof HTMLVideoElement) note(k, { t: ct.get.call(e.target) }) }, true)
  }
  const W = 64, H = 36
  const seen = new WeakSet()
  const c = document.createElement('canvas'); c.width = W; c.height = H
  const cx = c.getContext('2d', { willReadFrequently: true })
  function watch(v) {
    if (seen.has(v)) return
    seen.add(v)
    tm.video = v
    tm.marks.push({ at: performance.now(), kind: 'video' })
    const ctx = new AudioContext()
    ctx.resume()
    tm.ctx = ctx
    const src = ctx.createMediaElementSource(v)
    const sp = ctx.createScriptProcessor(1024, 2, 2)
    const g = ctx.createGain(); g.gain.value = 0
    src.connect(sp); sp.connect(g); g.connect(ctx.destination)
    let on = false, quiet = 0, heard = false
    sp.onaudioprocess = (e) => {
      const ch = e.inputBuffer.getChannelData(0)
      const ts = ctx.getOutputTimestamp()
      const at = (k) => ts.performanceTime + (e.playbackTime + k / ctx.sampleRate - ts.contextTime) * 1000
      let peak = 0
      for (let k = 0; k < ch.length; k++) {
        const a = Math.abs(ch[k]); if (a > peak) peak = a
        if (!on && a > 0.2) { on = true; quiet = 0; tm.beeps.push(at(k)) }
        else if (on) { if (a < 0.05) { if (++quiet > 4800) { on = false; quiet = 0 } } else quiet = 0 }
      }
      if (peak > 0.0005 && !heard) { heard = true; tm.sound.push(at(0)) }
      if (peak <= 0.0005) heard = false
    }
    let prev = null
    const frame = (now, md) => {
      try {
        cx.drawImage(v, 0, 0, W, H)
        const d = cx.getImageData(0, 0, W, H).data
        const grey = new Uint8Array(W * H)
        let mid = 0, n = 0, mv = 0
        for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) {
          const i = (y * W + x) * 4, l = (d[i] + d[i + 1] + d[i + 2]) / 3
          grey[y * W + x] = l
          if (x >= 26 && x < 38 && y >= 14 && y < 22) { mid += l; n++ } // inside the card's flash box (the middle third)
          if (prev) mv = Math.max(mv, Math.abs(l - prev[y * W + x]))
        }
        tm.frames.push({ at: md.expectedDisplayTime || now, mt: md.mediaTime, w: md.width, y: Math.round(mid / n), mv: prev ? Math.round(mv) : 255 })
        prev = grey
      } catch (e) { tm.frames.push({ at: now, err: String(e) }) }
      v.requestVideoFrameCallback(frame)
    }
    if (v.requestVideoFrameCallback) v.requestVideoFrameCallback(frame)
    else tm.marks.push({ at: performance.now(), kind: 'no requestVideoFrameCallback' })
  }
  const ranges = (r) => { const o = []; for (let i = 0; i < r.length; i++) o.push([+r.start(i).toFixed(3), +r.end(i).toFixed(3)]); return o }
  setInterval(() => {
    for (const v of document.querySelectorAll('video')) watch(v)
    const v = tm.video
    if (!v) return
    const q = v.getVideoPlaybackQuality ? v.getVideoPlaybackQuality() : {}
    const sb = tm.sbs.filter((s) => s.ms.readyState !== 'closed').map((s) => { try { return { type: s.type.split(';')[0], b: ranges(s.sb.buffered) } } catch { return { type: s.type, b: 'gone' } } })
    tm.samples.push({ at: performance.now(), t: +ct.get.call(v).toFixed(3), rs: v.readyState, p: v.paused, m: mu.get.call(v), r: pr.get.call(v), f: q.totalVideoFrames, d: q.droppedVideoFrames, b: ranges(v.buffered), sb, behind: v.dataset.behind })
  }, 250)
})()
