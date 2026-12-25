// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The big picker for sound tracks and subtitles: large tiles over the picture, the one in use ticked. It opens with the
// focus on that one; the arrows move between tiles, Esc or Back closes it and so does a press beside the tiles.
import { useEffect, useId, useRef, type KeyboardEvent } from 'react'
import { t } from '../../../i18n'
import { IconCheck } from '../../../icons'
import { isBackKey } from '../../../ui/spatial'

export type Tile = { id: number; title: string; sub?: string; detail?: string; active?: boolean }

/** A choice about what is picked, made under the tiles without closing them. */
export type Look = { label: string; value: string; options: [string, string][]; set: (value: string) => void }

export function TilePicker({ heading, hint, tiles, looks = [], onPick, onClose }: { heading: string; hint?: string; tiles: Tile[]; looks?: Look[]; onPick: (id: number) => void; onClose: () => void }) {
  const head = useId()
  const grid = useRef<HTMLDivElement | null>(null)
  useEffect(() => {
    (grid.current?.querySelector<HTMLButtonElement>('[aria-checked="true"]') ?? grid.current?.querySelector<HTMLButtonElement>('button'))?.focus({ preventScroll: true })
  }, [])
  const keys = (e: KeyboardEvent) => {
    if (e.key === 'Escape' || isBackKey(e)) { e.preventDefault(); e.stopPropagation(); onClose(); return }
    const all = [...(grid.current?.parentElement?.querySelectorAll<HTMLButtonElement>('button') ?? [])]
    const at = all.indexOf(document.activeElement as HTMLButtonElement)
    const back = document.dir === 'rtl' ? 'ArrowRight' : 'ArrowLeft', on = document.dir === 'rtl' ? 'ArrowLeft' : 'ArrowRight'
    const to = e.key === back || e.key === 'ArrowUp' ? at - 1 : e.key === on || e.key === 'ArrowDown' ? at + 1 : e.key === 'Home' ? 0 : e.key === 'End' ? all.length - 1 : -2
    if (to > -2 && at >= 0) { e.preventDefault(); all[Math.max(0, Math.min(all.length - 1, to))]?.focus() }
    // Nothing pressed in the picker steers the film; Tab stays among its buttons.
    if (e.key !== 'Tab') e.stopPropagation()
  }
  return (
    <div className="pb-picker" role="dialog" aria-modal="true" aria-labelledby={head} onClick={(e) => { e.stopPropagation(); onClose() }} onPointerUp={(e) => e.stopPropagation()} onKeyDown={keys}>
      <div className="pb-picker-box" onClick={(e) => e.stopPropagation()}>
        <h2 id={head}>{heading}</h2>
        {hint && <p className="pb-picker-hint">{hint}</p>}
        <div className="pb-picker-grid" ref={grid} role="radiogroup" aria-labelledby={head}>
          {tiles.map((x) => (
            <button key={x.id} type="button" role="radio" aria-checked={!!x.active} className={'pb-tile' + (x.active ? ' pb-active' : '')} onClick={() => { onPick(x.id); onClose() }}>
              {x.active && <span className="pb-tile-check" aria-hidden="true"><IconCheck /></span>}
              <span className="pb-tile-title"><bdi>{x.title}</bdi></span>
              {x.sub && <span className="pb-tile-sub">{x.sub}</span>}
              {x.detail && <span className="pb-tile-detail">{x.detail}</span>}
            </button>
          ))}
        </div>
        {looks.map((look) => (
          <div key={look.label} className="pb-picker-look" role="radiogroup" aria-label={look.label}>
            <span aria-hidden="true">{look.label}</span>
            {look.options.map(([value, name]) => (
              <button key={value} type="button" role="radio" aria-checked={value === look.value} className={'pb-chip' + (value === look.value ? ' pb-on' : '')} onClick={() => look.set(value)}>
                {value === look.value && <IconCheck />}{name}
              </button>
            ))}
          </div>
        ))}
        <button type="button" className="pb-chip pb-picker-close" onClick={onClose}>{t('Close')}</button>
      </div>
    </div>
  )
}
