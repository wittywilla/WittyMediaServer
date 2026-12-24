// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Skipping without a press (autoSkip.ts says when), and the short note that says so, with Undo. Credits with an
// episode after them count down to it instead, and the countdown can be stopped. It skips in the mini player too,
// where no note is drawn and no other episode is started.

import { useEffect, useRef, useState, type MouseEvent } from 'react'
import { t } from '../../../i18n'
import { getMyPreferences, type PlaybackSegment } from '../../api/client.generated'
import type { Http } from '../../api/http'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { skipStart, skipStep, type SkipAct } from './autoSkip'

const NOTE_MS = 8000
const NEXT_IN = 5

const said = (a: SkipAct): string => {
  switch (a.kind) {
    case 'intro': return t('Intro skipped')
    case 'recap': return t('Recap skipped')
    case 'credits': return t('Credits skipped')
    case 'commercial': return t('Adverts skipped')
    case 'preview': return t('Preview skipped')
    default: return a.name ? t('{name} skipped', { name: a.name }) : t('Part skipped')
  }
}

const stop = (e: { stopPropagation: () => void }) => e.stopPropagation()

export function AutoSkip({ http, segments, now, duration, live, rate, docked, party, seek, onNext, onCountdown }: {
  http: Http
  segments: PlaybackSegment[]
  now: number
  duration: number
  /** The picture is really playing, so its clock can be believed. */
  live: boolean
  rate: number
  docked: boolean
  party: 'none' | 'control' | 'follow'
  seek: (to: number) => void
  onNext?: () => void
  /** The countdown to the next episode takes the place of the Up next card. */
  onCountdown: () => void
}) {
  // Where the choices can't be read, nothing is skipped by itself and the buttons are still there.
  const { value: prefs, reload } = useReload(() => getMyPreferences(http))
  useChanges(['me'], reload)
  const state = useRef(skipStart())
  const [note, setNote] = useState<SkipAct | null>(null)
  const [left, setLeft] = useState(NEXT_IN)

  useEffect(() => {
    if (!prefs || !live) return
    // Fast playback moves further between two looks at the clock.
    const r = skipStep(state.current, segments, prefs.autoSkip, now, { duration, hasNext: !!onNext && !docked, party, maxStep: Math.max(3, rate * 1.5) })
    state.current = r.state
    if (!r.act) return
    setNote(r.act)
    if (r.act.next) { setLeft(NEXT_IN); onCountdown() } else seek(r.act.to)
  }, [now, live, prefs]) // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    if (!note) return
    if (!note.next) { const id = setTimeout(() => setNote(null), NOTE_MS); return () => clearTimeout(id) }
    if (left <= 0) { setNote(null); onNext?.(); return }
    // At the very end the element is paused by itself: that is no reason to wait.
    if (!live && !(duration > 0 && duration - now < 0.75)) return
    const id = setTimeout(() => setLeft((n) => n - 1), 1000)
    return () => clearTimeout(id)
  }, [note, left, live]) // eslint-disable-line react-hooks/exhaustive-deps
  // A seek away from the credits calls the countdown off.
  useEffect(() => { if (note?.next && (now < note.from - 1 || docked)) setNote(null) }, [note, now, docked])

  // The note goes with the press: the player takes the focus it had, so its keys go on working.
  const press = (e: MouseEvent<HTMLButtonElement>, then: () => void) => {
    if (document.activeElement === e.currentTarget) e.currentTarget.closest<HTMLElement>('.ap')?.focus({ preventScroll: true })
    then()
    setNote(null)
  }
  // The region stays in the page so the note's words are read out when it appears. The countdown is said once.
  return (
    <div className="pbk pbk-note" role="status" aria-live="polite" aria-atomic="false" onPointerDown={stop} onPointerUp={stop} onClick={stop} onDoubleClick={stop}>
      {note && !docked && (
        <div className="pbk-said">
          {note.next
            ? <><span className="sr-only">{t('Credits. The next episode starts soon.')}</span><span aria-hidden="true">{t('Credits · next episode in {count} s', { count: left })}</span></>
            : <span>{said(note)}</span>}
          {note.next
            ? <button type="button" className="pbk-btn" onClick={(e) => press(e, () => {})}>{t('Watch the credits')}</button>
            : <button type="button" className="pbk-btn" onClick={(e) => press(e, () => seek(note.from))}>{t('Undo')}</button>}
        </div>
      )}
    </div>
  )
}
