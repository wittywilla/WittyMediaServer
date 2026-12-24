// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What a double tap leaves over the picture: the side it was on lightens behind a curved edge, a ring spreads from the
// finger, three arrows run in the direction of the skip, and under them stands how far the run has gone. It stays while
// more taps come and then fades. One for every player.
import { useCallback, useEffect, useRef, useState } from 'react'
import { t, tn } from '../i18n'
import { MORE_TAPS_MS } from './gestures'
import './skipMark.css'

export type Skipped = {
  side: 'left' | 'right'; total: number
  /** Where the finger was, in parts of the picture's width (from its left edge) and height. */
  x: number; y: number
}

/** How wide the mark is, in parts of the picture. */
const WIDE = 0.42
const FADE_MS = 200

/** The mark that is up now, and how to put one up. */
export function useSkipMark() {
  const [mark, setMark] = useState<(Skipped & { n: number; going: boolean }) | null>(null)
  const timers = useRef<number[]>([])
  const stop = () => { timers.current.forEach((id) => window.clearTimeout(id)); timers.current = [] }
  useEffect(() => stop, [])
  const show = useCallback((s: Skipped) => {
    stop()
    setMark((was) => ({ ...s, n: (was?.n ?? 0) + 1, going: false }))
    timers.current = [
      window.setTimeout(() => setMark((m) => m && { ...m, going: true }), MORE_TAPS_MS),
      window.setTimeout(() => setMark(null), MORE_TAPS_MS + FADE_MS),
    ]
  }, [])
  return { mark, show }
}

export function SkipMark({ mark }: { mark: ReturnType<typeof useSkipMark>['mark'] }) {
  if (!mark) return null
  const back = mark.side === 'left'
  // In a language read from the right the start of the film is on the right, and so is Back.
  const onLeft = back !== (document.dir === 'rtl')
  const x = onLeft ? mark.x / WIDE : (mark.x - (1 - WIDE)) / WIDE
  return (
    <div key={mark.side} className={'skm' + (onLeft ? ' skm-left' : ' skm-right') + (mark.going ? ' skm-going' : '')} style={{ width: `${WIDE * 100}%` }}>
      <span key={mark.n} className="skm-ring" style={{ left: `${x * 100}%`, top: `${mark.y * 100}%` }} />
      <span className="skm-arrows" aria-hidden="true">
        {[0, 1, 2].map((i) => <svg key={i} viewBox="0 0 12 14"><path d="M1 1l10 6-10 6z" /></svg>)}
      </span>
      <span className="skm-words" aria-hidden="true">{tn('{count} second', '{count} seconds', mark.total)}</span>
      <span className="sr-only" role="status">{back ? t('Back {n} seconds', { n: mark.total }) : t('Forward {n} seconds', { n: mark.total })}</span>
    </div>
  )
}
