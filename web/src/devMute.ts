// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Silence for test runs: a dev server started with VITE_MUTE_ALL=1 makes the whole app silent on the machine it runs
// on, so a test that plays things never makes a sound on the tester's computer. Every <video> and <audio> is muted
// however the app sets it (a page that unmutes, a sound button, the TV preview's sound setting), and Web Audio is
// kept from the speakers. Pictures, decoding and the app's own sound settings all carry on as usual; only the output
// is silent. Never part of a release build: import.meta.env.DEV is false there, and the whole file drops out.

if (import.meta.env.DEV && import.meta.env.VITE_MUTE_ALL === '1') {
  const media = HTMLMediaElement.prototype
  const muted = Object.getOwnPropertyDescriptor(media, 'muted')!
  const volume = Object.getOwnPropertyDescriptor(media, 'volume')!
  // The app reads back what it set, so its own sound buttons still show what they would do; what plays is silent.
  const wanted = new WeakMap<HTMLMediaElement, { muted: boolean; volume: number }>()
  const want = (el: HTMLMediaElement) => { let w = wanted.get(el); if (!w) { w = { muted: false, volume: 1 }; wanted.set(el, w) } return w }
  Object.defineProperty(media, 'muted', {
    configurable: true,
    get() { return want(this).muted },
    set(v: boolean) { want(this).muted = !!v; muted.set!.call(this, true) },
  })
  Object.defineProperty(media, 'volume', {
    configurable: true,
    get() { return want(this).volume },
    set(v: number) { want(this).volume = v; volume.set!.call(this, 0) },
  })
  const play = media.play
  media.play = function (this: HTMLMediaElement) { muted.set!.call(this, true); volume.set!.call(this, 0); return play.call(this) }
  // Anything made before this ran, or straight from the page's HTML.
  const hush = () => document.querySelectorAll('video, audio').forEach((el) => { muted.set!.call(el, true); volume.set!.call(el, 0) })
  new MutationObserver(hush).observe(document.documentElement, { childList: true, subtree: true })
  hush()
  // Web Audio (the music visualiser, the TV's sound meter): everything still runs, through a gain of nothing at the end.
  const connect = AudioNode.prototype.connect as (this: AudioNode, ...a: unknown[]) => unknown
  const quiet = new WeakMap<BaseAudioContext, GainNode>()
  AudioNode.prototype.connect = function (this: AudioNode, ...a: unknown[]) {
    const to = a[0]
    if (to instanceof AudioDestinationNode) {
      const ctx = to.context
      let g = quiet.get(ctx)
      if (!g) { g = ctx.createGain(); g.gain.value = 0; connect.call(g, to); quiet.set(ctx, g) }
      return connect.call(this, g, ...a.slice(1))
    }
    return connect.apply(this, a)
  } as typeof AudioNode.prototype.connect
  console.info('[wms] VITE_MUTE_ALL: all sound is silenced on this machine')
}

export {}
