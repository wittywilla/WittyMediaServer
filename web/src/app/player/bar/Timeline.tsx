// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The player's timeline, over the full width above the bar: how far in, how far loaded, small gaps where chapters
// start, and above the pointer (or the finger that drags) a picture of the scene there with its time and chapter name.
// A slider for the keyboard and for screen readers: arrows move ten seconds, Page Up and Down a minute, Home and End.
import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from 'react'
import { t } from '../../../i18n'
import { clock } from '../media'

export type Mark = { start: number; name: string }

/** Whether there is a moment to jump to: any chapter that does not just mark the start. */
export const hasChapters = (marks: Mark[]) => marks.some((m) => m.start > 0.5)

export function Timeline({ now, duration, buffered, marks, showMarks = true, disabled = false, label, picture, dragOnly = false, onAim, onSeek }: {
  /** Seconds: where it is, how long it is, how far it has loaded. */
  now: number; duration: number; buffered: number
  /** The chapters, by their start in seconds, in order. */
  marks: Mark[]
  showMarks?: boolean
  disabled?: boolean
  label?: string
  /** A picture of the moment last told through onAim, once there is one. */
  picture?: string
  /** A phone's: the scene shows only while the timeline is dragged, not for a pointer that rests on it. */
  dragOnly?: boolean
  /** The moment under the pointer or the drag, in seconds; null when it left. */
  onAim?: (seconds: number | null) => void
  /** Asked once: on a click, when a drag is let go, on a key. */
  onSeek: (seconds: number) => void
}) {
  const box = useRef<HTMLDivElement | null>(null)
  const [aim, setAim] = useState<{ f: number; drag: boolean } | null>(null)
  const tell = (a: { f: number; drag: boolean } | null) => { setAim(a); onAim?.(a ? a.f * duration : null) }
  // Taken away while it is aimed at (the player moves to the corner): nothing is aimed at any more.
  const left = useRef(onAim)
  left.current = onAim
  useEffect(() => () => left.current?.(null), [])
  const fracAt = (e: PointerEvent) => {
    const r = box.current!.getBoundingClientRect()
    const x = Math.min(1, Math.max(0, (e.clientX - r.left) / Math.max(1, r.width)))
    return document.dir === 'rtl' ? 1 - x : x
  }
  const down = (e: PointerEvent) => {
    if (disabled || e.button !== 0) return
    e.currentTarget.setPointerCapture(e.pointerId)
    tell({ f: fracAt(e), drag: true })
  }
  const move = (e: PointerEvent) => { if (!disabled && (aim?.drag || (!dragOnly && e.pointerType === 'mouse'))) tell({ f: fracAt(e), drag: !!aim?.drag }) }
  const up = (e: PointerEvent) => {
    if (!aim?.drag) return
    const f = fracAt(e)
    tell(!dragOnly && e.pointerType === 'mouse' ? { f, drag: false } : null)
    onSeek(f * duration)
  }
  const keys = (e: KeyboardEvent) => {
    if (disabled) return
    const to = e.key === 'ArrowRight' ? now + 10 : e.key === 'ArrowLeft' ? now - 10 : e.key === 'PageUp' ? now + 60 : e.key === 'PageDown' ? now - 60 : e.key === 'Home' ? 0 : e.key === 'End' ? duration - 5 : null
    if (to === null) return
    e.preventDefault(); e.stopPropagation()
    onSeek(Math.max(0, Math.min(duration, to)))
  }
  const pct = (s: number) => (duration > 0 ? Math.min(100, Math.max(0, (s / duration) * 100)) : 0)
  const at = aim?.drag ? aim.f * 100 : pct(now)
  const aimed = aim ? aim.f * duration : 0
  const chapter = aim ? marks.filter((m) => m.start <= aimed + 0.5).pop() : undefined
  return (
    <div ref={box} className={'pb-seek' + (aim?.drag ? ' pb-scrubbing' : '')} role="slider" tabIndex={disabled ? -1 : 0} aria-disabled={disabled || undefined}
      aria-label={label ?? t('Position')} aria-valuemin={0} aria-valuemax={Math.round(duration)} aria-valuenow={Math.round(now)}
      aria-valuetext={t('{time} of {total}', { time: clock(now), total: clock(duration) })}
      onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerLeave={() => { if (!aim?.drag) tell(null) }} onPointerCancel={() => tell(null)} onKeyDown={keys}>
      <div className="pb-track" />
      <div className="pb-buf" style={{ inlineSize: pct(buffered) + '%' }} />
      <div className="pb-fill" style={{ inlineSize: at + '%' }} />
      {showMarks && duration > 0 && marks.filter((m) => m.start > 0.5).map((m) => <div key={m.start} className="pb-chap" style={{ insetInlineStart: pct(m.start) + '%' }} />)}
      <div className="pb-knob" style={{ insetInlineStart: at + '%' }} />
      {aim && duration > 0 && (
        <div className="pb-tip" style={{ insetInlineStart: `clamp(5.5rem, ${aim.f * 100}%, calc(100% - 5.5rem))` }} aria-hidden="true">
          {picture && <span className="pb-tip-pic"><img src={picture} alt="" /></span>}
          <span className="pb-tip-time" dir="ltr">{clock(aimed)}</span>
          {chapter && <span className="pb-tip-chap"><bdi>{chapter.name}</bdi></span>}
        </div>
      )}
    </div>
  )
}
