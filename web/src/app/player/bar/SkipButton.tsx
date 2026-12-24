// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// "Skip intro", "Skip credits" and their kin: a button over the picture while the title's place is inside such a
// part. It sits in the player's root, not in a bar, so it stays reachable while the bar is hidden.

import { t } from '../../../i18n'
import type { PlaybackSegment } from '../../api/client.generated'

export type SkipNow = { label: string; to: number; key: string }

// Which part wins when two overlap: the one that comes first.
const ORDER = ['recap', 'intro', 'commercial', 'custom', 'preview', 'credits']

const words = (s: PlaybackSegment): string => {
  switch (s.kind) {
    case 'intro': return t('Skip intro')
    case 'recap': return t('Skip recap')
    case 'credits': return t('Skip credits')
    case 'commercial': return t('Skip adverts')
    case 'preview': return t('Skip preview')
    default: return s.label?.trim() ? t('Skip {name}', { name: s.label.trim() }) : t('Skip this part')
  }
}

/**
 * The part playing at `now` (seconds of the title's place) that is worth a button: more than a second of it is
 * left, it isn't only a mark, and credits have something after them (credits that run to the end are what
 * "Up next" is for). A scene after the credits is where skipping them lands.
 */
export function skipNow(segments: PlaybackSegment[], now: number, duration: number): SkipNow | null {
  const live = segments
    .filter((s) => s.action !== 'mark' && s.kind !== 'postcredits' && ORDER.includes(s.kind) && s.endMs > s.startMs && now >= s.startMs / 1000 && now < s.endMs / 1000 - 1)
    .sort((a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind))
  for (const s of live) {
    let to = s.endMs / 1000
    if (s.kind === 'credits') {
      const after = segments.find((p) => p.kind === 'postcredits' && p.startMs > s.startMs && p.startMs <= s.endMs + 5000)
      if (after) to = Math.min(after.startMs, s.endMs) / 1000
      else if (duration > 0 && to >= duration - 5) continue
    }
    return { label: words(s), to, key: `${s.kind}:${s.startMs}` }
  }
  return null
}

/** Where the credits start, in seconds, when the title has them marked. */
export const creditsStart = (segments: PlaybackSegment[]): number | undefined => {
  const c = segments.find((s) => s.kind === 'credits' && s.endMs > s.startMs)
  return c ? c.startMs / 1000 : undefined
}

const stop = (e: { stopPropagation: () => void }) => e.stopPropagation()

export function SkipButton({ segments, now, duration, onSeek, raised, aside }: {
  segments: PlaybackSegment[]
  /** The title's place, in seconds: never the element's own clock. */
  now: number
  duration: number
  onSeek: (to: number) => void
  /** Something else (the Up next card) holds the corner: sit above it. */
  raised?: boolean
  /** The timeline's scene preview shows: give way to it. */
  aside?: boolean
}) {
  const skip = skipNow(segments, now, duration)
  // The region stays in the page so the button's words are read out once when it appears.
  return (
    <div className={'pbk' + (raised ? ' pbk-raised' : '') + (aside ? ' pb-aside' : '')} role="status" aria-live="polite" onPointerDown={stop} onPointerUp={stop} onClick={stop} onDoubleClick={stop}>
      {skip && <button key={skip.key} type="button" className="pbk-btn" onClick={(e) => {
        // The button goes with the part it skips: the player takes the focus it had, so its keys go on working.
        if (document.activeElement === e.currentTarget) e.currentTarget.closest<HTMLElement>('.ap')?.focus({ preventScroll: true })
        onSeek(skip.to)
      }}>{skip.label}</button>}
    </div>
  )
}
