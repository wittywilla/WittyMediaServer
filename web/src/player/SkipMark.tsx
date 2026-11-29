// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import type { SkipMark as Mark } from './pictureTaps'

// The mark a double tap leaves: on the side that was tapped, which way it went and how many seconds the run of taps
// has skipped so far. For the eye only: where the jump landed is said aloud by the controls, as for any seek.
export default function SkipMark({ mark }: { mark: Mark | null }) {
  if (!mark) return null
  return (
    <div key={mark.n} className={'skip-mark ' + (mark.dir < 0 ? 'back' : 'on')} aria-hidden="true">
      <span className="skip-mark-arrows">{mark.dir < 0 ? '◀◀' : '▶▶'}</span>
      <span className="skip-mark-n">{mark.dir < 0 ? '−' : '+'}{mark.total}</span>
    </div>
  )
}
