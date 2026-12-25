// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Inside the Flash player's frame (frame.html). The frame has no origin of its own, so it has no cookies and can't
// read the app or ask the server for anything of the person's. The app (player/flash/FlashPlayer.tsx) posts it the
// movie's bytes; it posts back `ready`, `loaded`, `failed` and `back`, the person asking for the app's own buttons.
'use strict';
(function () {
  // The app that frames this page is served by the same server.
  var home = new URL(location.href).origin
  var player = null

  function tell(what) { if (window.parent !== window) window.parent.postMessage({ flash: what }, home) }
  function leave() { window.parent.focus(); tell('back') }
  function isBack(e) { return e.key === 'Escape' || e.key === 'GoBack' || e.key === 'BrowserBack' || e.keyCode === 461 || e.keyCode === 10009 }

  // The way out by keyboard and remote, never the movie's to take.
  ;['keydown', 'keyup'].forEach(function (type) {
    window.addEventListener(type, function (e) {
      if (!isBack(e)) return
      e.preventDefault()
      e.stopImmediatePropagation()
      if (type === 'keydown' && !e.repeat) leave()
    }, true)
  })

  // By controller: the View button, or B held for a second.
  var view = false
  var held = 0
  setInterval(function () {
    var pads = document.hasFocus() && navigator.getGamepads ? navigator.getGamepads() : []
    var viewNow = false
    var bNow = false
    for (var i = 0; i < pads.length; i++) {
      var p = pads[i]
      if (!p) continue
      if (p.buttons[8] && p.buttons[8].pressed) viewNow = true
      if (p.buttons[1] && p.buttons[1].pressed) bNow = true
    }
    held = bNow ? held + 1 : 0
    if ((viewNow && !view) || held === 10) leave()
    view = viewNow
  }, 100)

  // Everything a movie could use to reach outside itself is off. The page's own rules say the same.
  var options = {
    allowScriptAccess: false, allowNetworking: 'none', openUrlMode: 'deny', allowFullscreen: false,
    autoplay: 'on', unmuteOverlay: 'hidden', splashScreen: false, preloader: false, contextMenu: 'off',
    warnOnUnsupportedContent: false, polyfills: false, showSwfDownload: false, upgradeToHttps: false, letterbox: 'on',
    logLevel: 'error',
    // Flash key codes: the arrows, space and Enter.
    gamepadButtonMapping: { 'dpad-up': 38, 'dpad-down': 40, 'dpad-left': 37, 'dpad-right': 39, south: 32, east: 13 },
  }

  function failed() {
    if (player) player.remove()
    tell('failed')
  }

  // The player's own crash screen is in its own words: the app says it in the person's language instead.
  function watch(el) {
    var root = el.shadowRoot
    if (!root) return
    var seen = new MutationObserver(function () {
      if (!root.querySelector('#panic')) return
      seen.disconnect()
      failed()
    })
    seen.observe(root, { childList: true, subtree: true })
  }

  window.addEventListener('message', function (e) {
    if (e.source !== window.parent || e.origin !== home || !e.data) return
    if (e.data.flash === 'focus') { window.focus(); if (player) player.focus(); return }
    if (e.data.flash !== 'load' || player || !(e.data.movie instanceof ArrayBuffer) || !window.RufflePlayer) return
    player = window.RufflePlayer.newest().createPlayer()
    player.tabIndex = 0
    document.getElementById('stage').appendChild(player)
    watch(player)
    var load = Object.assign({ data: new Uint8Array(e.data.movie) }, options)
    player.ruffle().load(load).then(function () { window.focus(); player.focus(); tell('loaded') }, failed)
  })
  window.addEventListener('load', function () { tell(window.RufflePlayer ? 'ready' : 'failed') })
})()
