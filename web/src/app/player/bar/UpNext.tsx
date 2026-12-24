// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The "Up next" card near the end of an episode: what plays next, with a countdown that plays it at zero when the
// viewer's settings say to go on by themselves. It sits in the player's root, for the computer's bar and the phone's.

import { useEffect, useRef, useState, type CSSProperties } from 'react'
import { t } from '../../../i18n'
import { getPicturePath, type NextUp } from '../../api/client.generated'
import { BASE } from '../../api/http'

const LAST_S = 30
const stop = (e: { stopPropagation: () => void }) => e.stopPropagation()

/** When the card comes up, in seconds: where the server says, else where the credits start, else the last 30 s. */
export const upNextAt = (next: NextUp, duration: number, credits?: number): number =>
  next.showAtMs != null ? next.showAtMs / 1000 : credits != null ? credits : Math.max(0, duration - LAST_S)

export function UpNext({ next, now, duration, credits, paused, held, aside, gone, onGone, onPlay, onAuto }: {
  next: NextUp
  /** The title's place, in seconds. */
  now: number
  duration: number
  /** Where the credits start, when they are marked. */
  credits?: number
  paused: boolean
  /** A menu or panel is open: the countdown waits. */
  held: boolean
  /** The timeline's scene preview shows: the card gives way to it, and its countdown waits. */
  aside?: boolean
  /** Cancelled or dismissed. The player keeps it, as the skip button sits higher only while the card is there. */
  gone: boolean
  onGone: () => void
  onPlay: () => void
  /** Where the countdown goes on by itself, when that differs from a press on Play now. */
  onAuto?: () => void
}) {
  const total = next.countdownSec > 0 ? Math.round(next.countdownSec) : 8
  const due = duration > 0 && now >= upNextAt(next, duration, credits)
  const [left, setLeft] = useState(total)
  const play = useRef(onPlay)
  play.current = onAuto ?? onPlay
  // At the very end the element is paused by itself: that is no reason to wait.
  const atEnd = duration > 0 && duration - now < 0.75
  const counting = due && !gone && next.autoplay && !held && !aside && (!paused || atEnd)

  // Gone back before the card's time: the countdown starts over when it comes up again.
  useEffect(() => { if (!due) setLeft(total) }, [due, total])
  useEffect(() => {
    if (!counting) return
    if (left <= 0) { play.current(); return }
    const id = setTimeout(() => setLeft((n) => n - 1), 1000)
    return () => clearTimeout(id)
  }, [counting, left])

  const show = due && !gone
  return (
    <div className={aside ? 'pbn-wrap pb-aside' : 'pbn-wrap'} onPointerDown={stop} onPointerUp={stop} onClick={stop} onDoubleClick={stop}>{/* design-ok: nothing to press; a press on the card stays off the picture */}
      <p className="pbn-say" role="status" aria-live="polite">{show ? `${t('Up next')}: ${next.title}` : ''}</p>
      {show && (
        <section className="pbn" aria-label={t('Up next')}>
          {next.picture && <img className="pbn-pic" src={BASE + getPicturePath(next.picture, { w: 480 })} alt="" decoding="async" />}
          <div className="pbn-text">
            <span className="pbn-kicker">{t('Up next')}</span>
            <strong className="pbn-title">{next.title}</strong>
            {next.subtitle && <span className="pbn-sub">{next.subtitle}</span>}
          </div>
          {next.autoplay && (
            <div className="pbn-count" role="timer" aria-live="off" aria-label={t('Plays in {count} s', { count: Math.max(0, left) })} style={{ '--pbn-left': Math.max(0, left) / total } as CSSProperties}>
              <svg className="pbn-ring" viewBox="0 0 36 36" aria-hidden="true"><circle className="pbn-ring-bg" cx="18" cy="18" r="16" /><circle className="pbn-ring-fg" cx="18" cy="18" r="16" pathLength="1" /></svg>
              <span className="pbn-num" aria-hidden="true">{Math.max(0, left)}</span>
            </div>
          )}
          <div className="pbn-acts">
            <button type="button" className="pbn-btn pbn-main" onClick={onPlay}>{t('Play now')}</button>
            <button type="button" className="pbn-btn" onClick={(e) => {
              // The card goes with the press: the player takes the focus it had.
              if (document.activeElement === e.currentTarget) e.currentTarget.closest<HTMLElement>('.ap')?.focus({ preventScroll: true })
              onGone()
            }}>{next.autoplay ? t('Cancel') : t('Dismiss')}</button>
          </div>
        </section>
      )}
    </div>
  )
}
