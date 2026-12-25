// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The timeline of "Edit scenes and skips": a lane each for skips, scenes and content, with the parts as blocks. A block
// is dragged to move it and by either end to stretch it; each of those is also a slider for the keyboard. Time runs left
// to right in every language, as it does in a player.

import { useRef, type KeyboardEvent, type PointerEvent } from 'react'
import { t } from '../../i18n'
import { clock } from './rules.ts'
import { stepFor, type Grip, type Lane } from './timelineModel.ts'

export type Block = {
  key: number
  name: string
  start: number
  /** Where it is drawn to. */
  end: number
  grips: Grip[]
  wrong?: boolean
}
/** What is in force from somewhere else: drawn faint, and not to be taken hold of. */
export type Ghost = { name: string; start: number; end: number }
export type BarLane = { id: Lane; label: string; blocks: Block[]; ghosts?: Ghost[] }

const gripLabel = (grip: Grip, name: string) =>
  grip === 'start' ? t('Start of {part}', { part: name }) : grip === 'end' ? t('End of {part}', { part: name }) : t('Move {part}', { part: name })

export function TimelineBar({ lanes, from, to, duration, at, frame, selected, onSelect, onPlace }: {
  lanes: BarLane[]
  from: number
  to: number
  duration: number
  /** The moment shown in the preview. */
  at: number
  frame: number
  selected: number | null
  onSelect: (lane: Lane, key: number) => void
  /** A grip taken to a time. Changes of one tag are one step to undo. */
  onPlace: (lane: Lane, key: number, grip: Grip, time: number, tag: string) => void
}) {
  const held = useRef<{ tag: string; offset: number; box: DOMRect; x: number; moved: boolean } | null>(null)
  const drags = useRef(0)
  const span = Math.max(0.001, to - from)
  const percent = (s: number) => ((s - from) / span) * 100
  const timeAt = (x: number, box: DOMRect) => from + ((x - box.left) / box.width) * span

  const grip = (lane: Lane, block: Block, which: Grip) => {
    const value = which === 'end' ? block.end : block.start
    return {
      role: 'slider' as const,
      tabIndex: 0,
      'aria-label': gripLabel(which, block.name),
      'aria-valuemin': 0,
      'aria-valuemax': Math.round(duration),
      'aria-valuenow': Math.round(value * 10) / 10,
      'aria-valuetext': clock(Math.round(value * 10) / 10),
      onPointerDown: (e: PointerEvent<HTMLElement>) => {
        if (e.button !== 0) return
        e.preventDefault()
        e.stopPropagation()
        e.currentTarget.focus({ preventScroll: true })
        e.currentTarget.setPointerCapture(e.pointerId)
        const box = e.currentTarget.closest('.tl-track')!.getBoundingClientRect()
        held.current = { tag: 'drag' + ++drags.current, offset: value - timeAt(e.clientX, box), box, x: e.clientX, moved: false }
        onSelect(lane, block.key)
      },
      onPointerMove: (e: PointerEvent<HTMLElement>) => {
        const h = held.current
        if (!h || !e.currentTarget.hasPointerCapture(e.pointerId)) return
        // A press is not a drag: it takes a few pixels to move anything.
        if (!h.moved && Math.abs(e.clientX - h.x) < 3) return
        h.moved = true
        onPlace(lane, block.key, which, Math.round((timeAt(e.clientX, h.box) + h.offset) * 10) / 10, h.tag)
      },
      onPointerUp: () => { held.current = null },
      onPointerCancel: () => { held.current = null },
      onFocus: () => onSelect(lane, block.key),
      onKeyDown: (e: KeyboardEvent) => {
        if (e.ctrlKey || e.metaKey || e.altKey) return
        const step = stepFor(e.key, e.shiftKey, frame)
        if (step === null) return
        e.preventDefault()
        e.stopPropagation()
        onPlace(lane, block.key, which, step === 'first' ? 0 : step === 'last' ? duration : value + step, `key${block.key}${which}`)
      },
    }
  }

  const shown = (start: number, end: number) => end > from && start < to
  const box = (start: number, end: number) => {
    const left = Math.max(0, percent(start))
    return { left: left + '%', width: Math.max(0, Math.min(100, percent(end)) - left) + '%' }
  }

  return (
    <div className="tl-bar" dir="ltr">
      {lanes.map((lane) => (
        <div key={lane.id} className="tl-lane" role="group" aria-label={lane.label}>
          <span className="tl-lane-name">{lane.label}</span>
          <div className="tl-track">
            {lane.ghosts?.filter((g) => shown(g.start, g.end)).map((g, i) => <span key={'g' + i} className="tl-ghost" style={box(g.start, g.end)} title={g.name}>{g.name}</span>)}
            {lane.blocks.filter((b) => shown(b.start, Math.max(b.end, b.start + 0.001))).map((b) => (
              <div key={b.key} className={'tl-part' + (b.key === selected ? ' on' : '') + (b.wrong ? ' wrong' : '')}>
                <div className={'tl-block tl-' + lane.id} style={box(b.start, b.end)} {...(b.grips.includes('move') ? grip(lane.id, b, 'move') : {})}><span aria-hidden="true">{b.name}</span></div>
                {b.grips.includes('start') && b.start >= from && <div className="tl-grip tl-grip-start" style={{ left: percent(b.start) + '%' }} {...grip(lane.id, b, 'start')} />}
                {b.grips.includes('end') && b.end <= to && <div className="tl-grip tl-grip-end" style={{ left: percent(b.end) + '%' }} {...grip(lane.id, b, 'end')} />}
              </div>
            ))}
            {at >= from && at <= to && <i className="tl-head" style={{ left: percent(at) + '%' }} />}
          </div>
        </div>
      ))}
    </div>
  )
}
