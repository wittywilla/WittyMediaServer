// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the phone and tablet bar keeps behind its Options button, as the Go version did: one row for each thing the
// computer's bar and its "…" hold. A row either does its work at once or hands over to the player's own panel; the
// scenes are listed here, a step in.
import { useEffect, useState, type ReactNode } from 'react'
import { t } from '../../../i18n'
import { IconBack, IconCheck } from '../../../icons'
import type { HoldFilm } from '../../../player/useScenesPause'
import { Sheet } from '../../../ui/Overlay'
import { clock } from '../media'
import type { MorePick, MoreSwitch } from './MoreMenu'
import type { Mark } from './Timeline'

export type OptionRow = { key: string; icon?: ReactNode; label: string; value?: string; disabled?: boolean; run: () => void }

export function OptionsSheet({ rows, marks, current, onScene, switches = [], picks = [], holdFilm, onClose }: {
  rows: OptionRow[]
  /** The scenes; with fewer than two there is no row for them. */
  marks: Mark[]; current: number; onScene: (seconds: number) => void
  switches?: MoreSwitch[]; picks?: MorePick[]
  holdFilm?: HoldFilm
  onClose: () => void
}) {
  const [scenes, setScenes] = useState(false)
  // eslint-disable-next-line react-hooks/exhaustive-deps
  useEffect(() => (scenes ? holdFilm?.() : undefined), [scenes])
  if (scenes) return (
    <Sheet title={t('Chapters')} onClose={onClose} className="pbs-sheet">
      <div className="pbs-rows">
        <button type="button" className="pbs-row" onClick={() => setScenes(false)}><span className="pbs-row-icon" aria-hidden="true"><IconBack /></span><span className="pbs-row-label">{t('Back')}</span></button>
        {marks.map((m, i) => (
          <button key={m.start} type="button" className="pbs-row" aria-current={i === current || undefined} onClick={() => { onScene(m.start); onClose() }}>
            <span className="pbs-row-icon" aria-hidden="true">{i === current && <IconCheck />}</span>
            <span className="pbs-row-label"><bdi>{m.name}</bdi></span>
            <span className="pbs-row-value" dir="ltr">{clock(m.start)}</span>
          </button>
        ))}
      </div>
    </Sheet>
  )
  return (
    <Sheet title={t('Playback settings')} onClose={onClose} className="pbs-sheet">
      <div className="pbs-rows">
        {rows.map((r) => (
          <button key={r.key} type="button" className="pbs-row" disabled={r.disabled} onClick={() => { if (r.key === 'chapters') setScenes(true); else { onClose(); r.run() } }}>
            <span className="pbs-row-icon" aria-hidden="true">{r.icon}</span>
            <span className="pbs-row-label"><bdi>{r.label}</bdi></span>
            {r.value && <span className="pbs-row-value"><bdi>{r.value}</bdi></span>}
          </button>
        ))}
        {switches.map((s) => (
          <button key={s.key} type="button" className="pbs-row" role="switch" aria-checked={s.on} onClick={() => s.set(!s.on)}>
            <span className="pbs-row-icon" aria-hidden="true">{s.on && <IconCheck />}</span>
            <span className="pbs-row-label">{s.label}</span>
          </button>
        ))}
        {picks.map((p) => (
          <label key={p.key} className="pbs-row pbs-pick">
            <span className="pbs-row-icon" aria-hidden="true" />
            <span className="pbs-row-label">{p.label}</span>
            <select className="select" value={p.value} onChange={(e) => p.set(e.target.value)}>{p.options.map(([v, label]) => <option key={v} value={v}>{label}</option>)}</select>
          </label>
        ))}
      </div>
    </Sheet>
  )
}
