// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useCallback, useEffect, useLayoutEffect, useRef, type RefObject } from 'react'
import Preview from './Preview'
import { setLook, type Look } from './look'
import { t } from '../../i18n'

// The full-screen guide's little player. It floats over the guide, at the foot of the screen on the right until
// someone moves it: its four-arrow handle drags it anywhere over the guide (or moves it with the arrow keys), and the
// place is kept as a share of the room across and down, so it lands in the same spot in any size of window.

const PAD = 8
const KEY_STEP = 0.05

const clamp = (n: number) => Math.round(Math.max(0, Math.min(1, n)) * 1000) / 1000

export default function CornerPlayer({ area, channel, label, look, width }: { area: RefObject<HTMLElement | null>; channel: string; label: string; look: Look; width: number }) {
  const box = useRef<HTMLElement | null>(null)
  const at = useRef(look.miniAt ?? { x: 1, y: 1 })
  useEffect(() => { at.current = look.miniAt ?? { x: 1, y: 1 } }, [look.miniAt])

  // The room it may use: the guide, as much of it as is on the screen, above a phone's floating bar.
  const room = useCallback(() => {
    const el = area.current
    if (!el) return null
    const r = el.getBoundingClientRect()
    const bar = parseFloat(getComputedStyle(el).getPropertyValue('--tabbar-space')) || 0
    const page = el.closest('.ctv-page')?.getBoundingClientRect()
    const top = Math.max(r.top, page?.top ?? 0, 0), bottom = Math.min(r.bottom, page?.bottom ?? Infinity, window.innerHeight - bar)
    return { left: r.left + PAD, top: top + PAD, w: r.width - PAD * 2, h: bottom - top - PAD * 2 }
  }, [area])

  const place = useCallback((x: number, y: number) => {
    const el = box.current, r = room()
    if (!el || !r) return
    const b = el.getBoundingClientRect()
    el.style.left = Math.round(r.left + clamp(x) * Math.max(0, r.w - b.width)) + 'px'
    el.style.top = Math.round(r.top + clamp(y) * Math.max(0, r.h - b.height)) + 'px'
  }, [room])

  useLayoutEffect(() => { place(at.current.x, at.current.y) })
  useEffect(() => {
    const again = () => place(at.current.x, at.current.y)
    const el = area.current
    const seen = new ResizeObserver(again)
    if (el) seen.observe(el)
    if (box.current) seen.observe(box.current)
    window.addEventListener('resize', again)
    el?.closest('.ctv-page')?.addEventListener('scroll', again, { passive: true })
    return () => { seen.disconnect(); window.removeEventListener('resize', again); el?.closest('.ctv-page')?.removeEventListener('scroll', again) }
  }, [area, place])

  const keep = (x: number, y: number) => { at.current = { x: clamp(x), y: clamp(y) }; setLook({ miniAt: at.current }) }

  const onDrag = (e: React.PointerEvent) => {
    const el = box.current, r = room()
    if (!el || !r) return
    e.preventDefault()
    const b = el.getBoundingClientRect()
    const dx = e.clientX - b.left, dy = e.clientY - b.top
    const spanX = Math.max(1, r.w - b.width), spanY = Math.max(1, r.h - b.height)
    let x = at.current.x, y = at.current.y
    const move = (ev: PointerEvent) => {
      x = clamp((ev.clientX - dx - r.left) / spanX); y = clamp((ev.clientY - dy - r.top) / spanY)
      place(x, y)
    }
    const up = () => {
      window.removeEventListener('pointermove', move)
      window.removeEventListener('pointerup', up)
      window.removeEventListener('pointercancel', up)
      keep(x, y)
    }
    window.addEventListener('pointermove', move)
    window.addEventListener('pointerup', up)
    window.addEventListener('pointercancel', up)
  }
  const onKey = (e: React.KeyboardEvent) => {
    const { x, y } = at.current
    switch (e.key) {
      case 'ArrowLeft': keep(x - KEY_STEP, y); break
      case 'ArrowRight': keep(x + KEY_STEP, y); break
      case 'ArrowUp': keep(x, y - KEY_STEP); break
      case 'ArrowDown': keep(x, y + KEY_STEP); break
      case 'Home': keep(0, y); break
      case 'End': keep(1, y); break
      default: return
    }
    e.preventDefault(); e.stopPropagation()
  }

  return (
    <aside ref={box} className="ctv-corner-player" aria-label={t('Playing now')}>
      <button type="button" className="ctv-corner-move" onPointerDown={onDrag} onKeyDown={onKey}
        aria-label={t('Move the player')} title={t('Drag to move, or use the arrow keys')}>
        <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
          <path d="M12 2v20M2 12h20M12 2l-3 3M12 2l3 3M12 22l-3-3M12 22l3-3M2 12l3-3M2 12l3 3M22 12l-3-3M22 12l-3 3" />
        </svg>
      </button>
      <Preview channel={channel} label={label} look={look} max={width} start={width} mini />
    </aside>
  )
}
