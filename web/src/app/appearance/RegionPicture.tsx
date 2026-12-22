// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The frame as a picture of the screen: each part sits in its place. Drag it by its grip onto a place it may go, or
// pick it up with Enter (OK on a remote), move it with the arrow keys, drop it with Enter and put it back with Escape.

import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from 'react'
import { announce } from '../../announce'
import { t, said } from '../../i18n'
import { IconGrip } from '../../icons'
import { stepPosition, type Placements, type Region } from './model.ts'

/** The places of the picture, in reading order. '' is where the look puts what hasn't been placed. */
const PLACES = ['top', 'centre', 'center', 'floating', 'start', 'side', 'nav', 'dock', 'bottom', 'end', '']

export function RegionPicture({ regions, placements, selected, select, move, word, disabled, show }: {
  regions: Region[]; placements: Placements; selected: string; select: (id: string) => void
  move: (id: string, position: string) => void; word: (position: string) => string; disabled: boolean
  /** What a part shows in its tile. */
  show: (r: Region) => ReactNode
}) {
  // The part that is picked up, and the place it is over. Nothing changes until it is dropped.
  const [held, setHeld] = useState<{ id: string; at: string } | null>(null)
  const drag = useRef<{ id: string; x: number; y: number; moved: boolean } | null>(null)
  const box = useRef<HTMLDivElement | null>(null)
  // A tile moved to another place is a new element: the focus follows it.
  const refocus = useRef('')
  useEffect(() => {
    if (!refocus.current) return
    box.current?.querySelector<HTMLElement>(`[data-region="${CSS.escape(refocus.current)}"]`)?.focus({ preventScroll: true })
    refocus.current = ''
  })

  const shown = regions.filter((r) => placements[r.id]?.visible ?? !r.off)
  const placeOf = (r: Region) => (held?.id === r.id ? held.at : placements[r.id]?.position ?? '')
  const holder = regions.find((r) => r.id === held?.id)
  // Only places that hold something, or that what is picked up may go to, are drawn.
  const places = [...new Set([...PLACES, ...shown.map(placeOf), ...(holder?.positions ?? [])])]
    .filter((p) => shown.some((r) => placeOf(r) === p) || !!holder?.positions?.includes(p))

  const name = (r: Region) => said(r.label)
  const pick = (r: Region) => {
    if (disabled || !r.positions?.length) return
    setHeld({ id: r.id, at: placements[r.id]?.position ?? '' })
    announce(t('{name} picked up. Arrow keys move it, Enter drops it, Escape puts it back.', { name: name(r) }))
  }
  const drop = (r: Region, at: string) => {
    setHeld(null)
    if (!r.positions?.includes(at) || at === (placements[r.id]?.position ?? '')) { announce(t('{name} was not moved.', { name: name(r) })); return }
    move(r.id, at)
    announce(t('{name} moved to: {place}', { name: name(r), place: word(at) }))
  }
  const cancel = (r: Region) => { refocus.current = r.id; setHeld(null); announce(t('{name} was not moved.', { name: name(r) })) }

  const keys = (e: KeyboardEvent, r: Region) => {
    if (held?.id !== r.id) return
    const rtl = document.documentElement.dir === 'rtl'
    const by = e.key === 'ArrowDown' || e.key === (rtl ? 'ArrowLeft' : 'ArrowRight') ? 1
      : e.key === 'ArrowUp' || e.key === (rtl ? 'ArrowRight' : 'ArrowLeft') ? -1 : 0
    if (by) {
      e.preventDefault(); e.stopPropagation()
      const at = stepPosition(r.positions, held.at, by) ?? held.at
      refocus.current = r.id
      setHeld({ id: r.id, at })
      announce(word(at))
    } else if (e.key === 'Escape' || e.key === 'GoBack' || e.key === 'BrowserBack') {
      e.preventDefault(); e.stopPropagation()
      cancel(r)
    }
  }

  const under = (e: PointerEvent) => document.elementFromPoint(e.clientX, e.clientY)?.closest<HTMLElement>('[data-drop]')?.dataset.drop
  const start = (e: PointerEvent, r: Region) => {
    if (disabled || !r.positions?.length) return
    e.preventDefault(); e.stopPropagation()
    e.currentTarget.setPointerCapture(e.pointerId)
    drag.current = { id: r.id, x: e.clientX, y: e.clientY, moved: false }
    select(r.id)
    setHeld({ id: r.id, at: placements[r.id]?.position ?? '' })
  }
  const dragged = (e: PointerEvent) => {
    const d = drag.current
    if (d && Math.hypot(e.clientX - d.x, e.clientY - d.y) > 6) d.moved = true
    if (!d?.moved) return
    // The tile stays where it was; only the place under the finger is marked.
    box.current?.querySelectorAll<HTMLElement>('[data-drop]').forEach((el) => el.classList.toggle('over', el.dataset.drop === under(e)))
  }
  const end = (e: PointerEvent, cancelled: boolean) => {
    const d = drag.current
    drag.current = null
    box.current?.querySelectorAll('.over').forEach((el) => el.classList.remove('over'))
    const r = regions.find((x) => x.id === d?.id)
    if (!d || !r) return
    const at = under(e)
    if (!cancelled && d.moved && at !== undefined) drop(r, at)
    else setHeld(null)
  }

  return (
    <div className="ap-screen" ref={box} role="group" aria-label={t('The parts of the frame, where they are')}>
      {places.map((p) => (
        <div key={p || 'look'} className={'ap-place ap-place-' + (p || 'look') + (holder?.positions?.includes(p) ? ' open' : '')} data-drop={p}>
          <span className="muted">{p ? word(p) : t('Where the look puts it')}</span>
          {shown.filter((r) => placeOf(r) === p).map((r) => (
            <span key={r.id} className={'ap-tile' + (selected === r.id ? ' on' : '') + (held?.id === r.id ? ' held' : '')}>
              {!!r.positions?.length && !disabled ? (
                <span className="ap-grip" aria-hidden="true" onPointerDown={(e) => start(e, r)} onPointerMove={dragged} onPointerUp={(e) => end(e, false)} onPointerCancel={(e) => end(e, true)}><IconGrip /></span>
              ) : <span className="ap-grip none" aria-hidden="true" />}
              <button type="button" data-region={r.id} aria-pressed={selected === r.id}
                aria-label={held?.id === r.id ? t('{name}, picked up', { name: name(r) }) : name(r)}
                onKeyDown={(e) => keys(e, r)}
                onBlur={(e) => { if (held?.id === r.id && !drag.current && e.relatedTarget) setHeld(null) }}
                // A click with no pointer (detail 0) is Enter, Space or a remote's OK: it picks up and drops.
                onClick={(e) => { select(r.id); if (e.detail) return; if (held?.id === r.id) drop(r, held.at); else pick(r) }}>
                {show(r)}
              </button>
            </span>
          ))}
        </div>
      ))}
    </div>
  )
}
