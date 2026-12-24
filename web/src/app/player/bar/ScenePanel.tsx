// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Scenes: every chapter as a picture with its start and its name, the one playing now marked. Opened by Chapters.
import { useEffect, useRef } from 'react'
import { t, tn } from '../../../i18n'
import { IconClose } from '../../../icons'
import type { HoldFilm } from '../../../player/useScenesPause'
import { isBackKey } from '../../../ui/spatial'
import { clock } from '../media'
import type { Mark } from './Timeline'

export function ScenePanel({ marks, current, picture, onPick, onClose, hold }: {
  marks: Mark[]; current: number
  /** The address of a chapter's picture; none where the title has no pictures. */
  picture?: (i: number) => string | undefined
  onPick: (seconds: number) => void; onClose: (refocus: boolean) => void
  /** Pauses the film for as long as the panel is open, where the viewer's setting says so. */
  hold?: HoldFilm
}) {
  // eslint-disable-next-line react-hooks/exhaustive-deps
  useEffect(() => hold?.(), [])
  const grid = useRef<HTMLDivElement | null>(null)
  useEffect(() => {
    const now = grid.current?.querySelector<HTMLElement>('[aria-current="true"]') ?? grid.current?.querySelector<HTMLElement>('button')
    now?.scrollIntoView({ block: 'nearest' })
    now?.focus({ preventScroll: true })
  }, [])
  return (
    <div className="pb-scenes" role="dialog" aria-label={t('Scenes')} onClick={(e) => e.stopPropagation()}
      onKeyDown={(e) => { if (e.key === 'Escape' || isBackKey(e)) { e.preventDefault(); onClose(true) } e.stopPropagation() }}>
      <div className="pb-scenes-head">
        <h2>{t('Scenes')}</h2>
        <span className="pb-item-note">{tn('{count} scene', '{count} scenes', marks.length)}</span>
        <button type="button" className="pb-ibtn" onClick={() => onClose(true)} aria-label={t('Close scenes')}><IconClose /></button>
      </div>
      <div className="pb-scene-grid" ref={grid}>
        {marks.map((m, i) => {
          const src = picture?.(i)
          return (
            <div key={m.start} className={'pb-scene' + (i === current ? ' pb-now' : '')}>
              <button type="button" className="pb-scene-thumb" onClick={() => onPick(m.start)} aria-label={t('Play {name}, from {time}', { name: m.name, time: clock(m.start) })} aria-current={i === current || undefined}>
                {src ? <img src={src} alt="" loading="lazy" /> : <span className="pb-scene-num">{i + 1}</span>}
                {i === current && <span className="pb-scene-now">{t('Now playing')}</span>}
                <span className="pb-scene-time">{clock(m.start)}</span>
              </button>
              <div className="pb-scene-name"><span className="pb-item-note">{i + 1}.</span> <bdi>{m.name}</bdi></div>
            </div>
          )
        })}
      </div>
    </div>
  )
}
