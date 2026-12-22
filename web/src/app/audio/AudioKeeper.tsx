// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Always mounted inside the player host, and draws nothing: goes on to a book's next file when one ends, keeps the
// speed from file to file, and runs the sleep timer, whichever page is open.

import { useEffect, useRef } from 'react'
import { playPath } from '../player/media'
import { mediaSpec } from '../player/mediaSpec'
import { usePlayerHost } from '../player/PlayerHost'
import { useSession } from '../session'
import { forgetBook, inBook, listening, setSleep, setSpeed, speedNow, theBook } from './book'
import { playerMedia } from './handle'
import { chapterEnd, nextFile } from './model'

const LOOK_MS = 500

export function AudioKeeper() {
  const { http } = useSession()
  const host = usePlayerHost()
  const latest = useRef(host)
  latest.current = host
  const playing = host.playing?.kind === 'media' ? host.playing.id : null

  useEffect(() => forgetBook, [])

  useEffect(() => {
    if (!playing || !inBook(playing)) {
      if (listening().sleep.kind !== 'off') setSleep('off')
      return
    }
    let element: HTMLMediaElement | null = null
    let done = false
    // For "end of chapter": where it ends, and the last time seen, to tell a jump from playing on.
    let end: number | null = null
    let last = 0
    const look = () => {
      const m = element
      const book = theBook()
      if (!m || !book) return
      const { sleep } = listening()
      const ms = m.currentTime * 1000
      if (sleep.kind === 'chapter') {
        if (end === null || Math.abs(ms - last) > 5000) end = chapterEnd(book.chapters, ms)
        if (ms >= end - 250 && !m.paused) { m.pause(); setSleep('off'); end = null }
      } else {
        end = null
        if (sleep.until && Date.now() >= sleep.until) { m.pause(); setSleep('off') }
      }
      last = ms
      if (!m.ended || done) return
      done = true
      if (listening().sleep.kind === 'chapter') { setSleep('off'); return }
      const next = nextFile(book.files, playing)
      if (!next) return
      // In the corner the next file takes this one's place; on the player's own page, the page goes to it.
      if (latest.current.playing?.docked) latest.current.register(mediaSpec(http, next, 0))
      else latest.current.handOver(playPath(next, { at: 0 }))
    }
    const rated = () => { if (element && element.readyState > 0 && element.playbackRate !== speedNow()) setSpeed(element.playbackRate) }
    const loaded = () => { if (element) element.defaultPlaybackRate = element.playbackRate = speedNow() }
    const events: [string, () => void][] = [['timeupdate', look], ['ended', look], ['ratechange', rated], ['loadedmetadata', loaded]]
    const drop = () => { events.forEach(([e, f]) => element?.removeEventListener(e, f)) }
    // The player is loaded on demand and draws its element when it can: looked for until it is there.
    const find = () => {
      const m = playerMedia()
      if (m && m !== element) {
        drop()
        element = m
        events.forEach(([e, f]) => m.addEventListener(e, f))
        loaded()
      }
      look()
    }
    find()
    const id = window.setInterval(find, LOOK_MS)
    return () => { window.clearInterval(id); drop() }
  }, [http, playing])

  return null
}
