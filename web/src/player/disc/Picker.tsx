// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useId, useRef } from 'react'
import { t } from '../../i18n'
import { isBack } from './hooks'

export type Tile = { id: number; title: string; sub?: string; detail?: string; active?: boolean }

/** A choice of audio, subtitle or camera angle as large tiles over the picture, the chosen one marked. */
export function Picker({ heading, hint, tiles, onPick, onClose }: { heading: string; hint?: string; tiles: Tile[]; onPick: (id: number) => void; onClose: () => void }) {
  const head = useId()
  const grid = useRef<HTMLDivElement | null>(null)
  const box = useRef<HTMLDivElement | null>(null)
  // The player draws again often and hands over a new function each time: focus is placed once, not on every draw.
  const close = useRef(onClose)
  close.current = onClose
  useEffect(() => {
    const first = grid.current?.querySelector<HTMLButtonElement>('.active') ?? grid.current?.querySelector<HTMLButtonElement>('button')
    first?.focus({ preventScroll: true })
    // Escape and Back close it before anything else hears them; the arrows move between the tiles.
    const onKey = (e: KeyboardEvent) => {
      if (isBack(e)) { e.stopImmediatePropagation(); e.preventDefault(); close.current(); return }
      const keys = ['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown']
      if (!keys.includes(e.key)) return
      const all = [...(box.current?.querySelectorAll<HTMLButtonElement>('button') ?? [])]
      const at = all.indexOf(document.activeElement as HTMLButtonElement)
      if (at < 0) return
      e.preventDefault(); e.stopPropagation()
      const to = all[at + (e.key === 'ArrowLeft' || e.key === 'ArrowUp' ? -1 : 1)]
      to?.focus()
    }
    window.addEventListener('keydown', onKey, true)
    return () => window.removeEventListener('keydown', onKey, true)
  }, [])
  return (
    <div className="dp-picker" role="dialog" aria-modal="true" aria-labelledby={head} onClick={(e) => { e.stopPropagation(); onClose() }} onDoubleClick={(e) => e.stopPropagation()}>
      <div className="dp-picker-box" ref={box} onClick={(e) => e.stopPropagation()}>
        <h2 id={head}>{heading}</h2>
        {hint && <p className="dp-picker-hint">{hint}</p>}
        <div className="dp-picker-grid" ref={grid}>
          {tiles.map((x) => (
            <button key={x.id} type="button" className={'dp-tile' + (x.active ? ' active' : '')} aria-pressed={!!x.active} onClick={() => { onPick(x.id); onClose() }}>
              {x.active && <span className="dp-tile-check" aria-hidden="true">✓</span>}
              <span className="dp-tile-title">{x.title}</span>
              {x.sub && <span className="dp-tile-sub">{x.sub}</span>}
              {x.detail && <span className="dp-tile-detail">{x.detail}</span>}
            </button>
          ))}
        </div>
        <button type="button" className="dp-btn" onClick={onClose}>{t('Close')}</button>
      </div>
    </div>
  )
}
