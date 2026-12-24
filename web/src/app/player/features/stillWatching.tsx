// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// "Are you still watching?": after the person's number of episodes started by autoplay with nothing pressed (a key, a
// pointer, a remote), the player pauses and asks before it goes on. The number is in their preferences (0 is never).

import { useEffect, useRef, useState, type RefObject } from 'react'
import { t } from '../../../i18n'
import { getMyPreferences } from '../../api/client.generated'
import type { Http } from '../../api/http'
import './features.css'

const USUAL = 3
// Episodes started by themselves since anything was pressed. Kept while the player goes from one title to the next.
let unattended = 0
/** Someone is there. */
export const pressed = () => { unattended = 0 }

/**
 * `auto` is called where autoplay would go on: it does, or asks first. A press on "Play next" is not autoplay and
 * doesn't come through here.
 */
export function useStillWatching(http: Http, playing: string, video: RefObject<HTMLVideoElement | null>) {
  const most = useRef(USUAL)
  const [waiting, setWaiting] = useState<{ go: () => void } | null>(null)
  useEffect(() => {
    setWaiting(null)
    let on = true
    getMyPreferences(http).then((p) => { if (on) most.current = p.stillWatching }, () => {})
    return () => { on = false }
  }, [http, playing])
  useEffect(() => {
    const events = ['keydown', 'pointerdown'] as const
    events.forEach((e) => window.addEventListener(e, pressed, true))
    return () => events.forEach((e) => window.removeEventListener(e, pressed, true))
  }, [])
  const auto = (go: () => void) => {
    if (waiting) return
    if (most.current > 0 && unattended >= most.current) { video.current?.pause(); setWaiting({ go }); return }
    unattended++
    go()
  }
  const answer = (on: boolean) => {
    pressed()
    const w = waiting
    setWaiting(null)
    if (on) w?.go()
  }
  return { asking: !!waiting, auto, answer }
}

export function StillWatching({ onGoOn, onStop }: { onGoOn: () => void; onStop: () => void }) {
  const first = useRef<HTMLButtonElement | null>(null)
  useEffect(() => { first.current?.focus({ preventScroll: true }) }, [])
  return (
    <div className="apf-ask" role="alertdialog" aria-label={t('Are you still watching?')}>
      <p>{t('Are you still watching?')}</p>
      <button ref={first} type="button" className="ap-pill ap-accent" onClick={onGoOn}>{t('Keep watching')}</button>
      <button type="button" className="ap-pill" onClick={onStop}>{t('Stop here')}</button>
    </div>
  )
}
