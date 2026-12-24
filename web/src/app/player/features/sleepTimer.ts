// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The sleep timer of films and episodes: the minutes the music player offers, or the end of this one. The sound fades
// over the last seconds, then it pauses.

import { useEffect, useRef, useState, type RefObject } from 'react'
import { t } from '../../../i18n'
import { volumeKept } from '../../music/prefs'

const FADE_S = 10
const MINUTES = [15, 30, 45, 60, 90]
type Sleep = { minutes: number; until: number } | 'end' | null

// A timer in minutes goes on from one title to the next.
let kept: Sleep = null

export function useSleepTimer(playing: string, video: RefObject<HTMLVideoElement | null>, left: number | null, onSlept: () => void) {
  const [sleep, setSleep] = useState<Sleep>(() => {
    // A new player: "this one" was another, and a time gone by while nothing played is over.
    if (kept === 'end' || (kept && kept.until <= Date.now())) kept = null
    return kept
  })
  const now = useRef({ left, onSlept })
  now.current = { left, onSlept }
  const set = (next: Sleep) => { kept = next; setSleep(next) }
  // "The end of this one" is over with that one.
  const was = useRef(playing)
  useEffect(() => { if (was.current !== playing) { was.current = playing; if (kept === 'end') set(null) } }, [playing])
  useEffect(() => {
    if (!sleep) return
    const m = video.current
    let faded = false
    const id = window.setInterval(() => {
      if (!m) return
      const remaining = sleep === 'end' ? (m.ended ? 0 : now.current.left) : (sleep.until - Date.now()) / 1000
      if (remaining === null) return
      if (remaining <= 0.4) {
        now.current.onSlept()
        m.pause()
        set(null)
      } else if (remaining <= FADE_S && !m.paused) {
        faded = true
        m.volume = volumeKept() * (remaining / FADE_S)
      } else if (faded) {
        faded = false
        m.volume = volumeKept()
      }
    }, 250)
    return () => {
      window.clearInterval(id)
      if (faded && m) m.volume = volumeKept()
    }
  }, [sleep]) // eslint-disable-line react-hooks/exhaustive-deps

  const value = !sleep ? '0' : sleep === 'end' ? 'end' : String(sleep.minutes)
  const choose = (v: string) => {
    const minutes = Number(v)
    set(v === 'end' ? 'end' : minutes ? { minutes, until: Date.now() + minutes * 60_000 } : null)
  }
  const options: [string, string][] = [['0', t('Off')], ['end', t('End of this one')], ...MINUTES.map((n): [string, string] => [String(n), t('{n} minutes', { n })])]
  const stopsAt = sleep && sleep !== 'end' ? t('Playback stops at {time}', { time: new Date(sleep.until).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' }) }) : ''
  return {
    /** Whether it stops at the end of this one: autoplay doesn't go on then. */
    atEnd: sleep === 'end',
    pick: { key: 'sleep', label: t('Sleep timer'), value, options, set: choose },
    stopsAt,
  }
}
