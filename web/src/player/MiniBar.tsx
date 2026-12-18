// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import type { ReactNode } from 'react'
import { IconClose, IconExpand } from '../icons'
import { t } from '../i18n'

// The mini player's bar, the same for everything that plays in the player dock (PlayerDock):
// a line for how far through, what's playing, the player's own buttons, then Full player and
// Stop, always last. A film or episode (VideoPlayer) and a WittyTV channel (pages/tv/TvMini) both
// draw it, so the mini player looks and works the same whatever is in it.
export type MiniLine = { label: string; max: number; now: number; text?: string }

export default function MiniBar({ line, title, sub, onExpand, onClose, children, after, framed }: {
  line?: MiniLine | null
  title: ReactNode
  sub?: ReactNode
  onExpand: () => void
  onClose: () => void
  children?: ReactNode // the player's own buttons, before Full player and Stop
  after?: ReactNode    // below the bar, such as the remote's sheet
  framed?: boolean     // in the app frame's corner, which draws the name, Full player and Stop itself
}) {
  return (
    <div className="mini-bar" onClick={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()}>
      {line && line.max > 0 && (
        <div className="mini-progress" role="progressbar" aria-label={line.label} aria-valuemin={0} aria-valuemax={Math.round(line.max)} aria-valuenow={Math.round(line.now)} aria-valuetext={line.text}>
          <i style={{ width: Math.max(0, Math.min(100, (line.now / line.max) * 100)) + '%' }} />
        </div>
      )}
      <div className="mini-info" onClick={onExpand}>{/* design-ok: a mouse's shortcut; the Full player button beside it does the same for a remote */}
        <div className="mini-title">{title}</div>
        <div className="mini-sub">{sub}</div>
      </div>
      <div className="mini-btns">
        {children}
        {!framed && <button className="ibtn" onClick={onExpand} title={t('Full player')} aria-label={t('Full player')}><IconExpand /></button>}
        {!framed && <button className="ibtn" onClick={onClose} title={t('Stop')} aria-label={t('Stop')}><IconClose /></button>}
      </div>
      {after}
    </div>
  )
}
