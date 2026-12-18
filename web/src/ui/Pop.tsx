// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { usableHeight } from './overlayFoot'

// A button with something that opens from it. Escape and a press elsewhere close it, and
// Escape stops there: it shouldn't also close the player underneath. What opens is placed on
// the page itself, as these buttons are often inside rows that scroll and would cut it off.
export function Pop({ label, icon, children, className, on, up }: { label: string; icon: ReactNode; children: (close: () => void) => ReactNode; className?: string; on?: boolean; up?: boolean }) {
  const [open, setOpen] = useState(false)
  const box = useRef<HTMLDivElement>(null)
  const body = useRef<HTMLDivElement>(null)
  const [place, setPlace] = useState<{ left: number; top: number } | null>(null)
  useLayoutEffect(() => {
    if (!open) { setPlace(null); return }
    const b = box.current?.getBoundingClientRect(), m = body.current?.getBoundingClientRect()
    if (!b || !m) return
    const room = 8
    const left = Math.max(room, Math.min(innerWidth - m.width - room, b.right - m.width))
    const below = b.bottom + room
    const above = b.top - m.height - room
    const fitsBelow = below + m.height <= usableHeight() - room
    const top = up ? (above >= room ? above : below) : fitsBelow ? below : Math.max(room, above)
    setPlace({ left, top })
    body.current?.querySelector<HTMLElement>('[autofocus], input, button, a')?.focus({ preventScroll: true })
  }, [open, up])
  useEffect(() => {
    if (!open) return
    const out = (e: PointerEvent) => { if (!box.current?.contains(e.target as Node) && !body.current?.contains(e.target as Node)) setOpen(false) }
    const esc = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' && e.key !== 'GoBack' && e.key !== 'BrowserBack') return
      e.preventDefault()
      e.stopImmediatePropagation()
      setOpen(false)
      box.current?.querySelector<HTMLElement>(':scope > button')?.focus()
    }
    window.addEventListener('pointerdown', out)
    window.addEventListener('keydown', esc, true)
    return () => { window.removeEventListener('pointerdown', out); window.removeEventListener('keydown', esc, true) }
  }, [open])
  return (
    <div className="mp-pop" ref={box}>
      <button type="button" className={'mp-ibtn ' + (className || '') + (on ? ' on' : '')} aria-label={label} title={label} aria-haspopup="true" aria-expanded={open} onClick={() => setOpen(!open)}>{icon}</button>
      {open && createPortal(
        <div className="mp-pop-body" ref={body} role="group" aria-label={label} style={place ? { left: place.left, top: place.top } : { left: 0, top: 0, visibility: 'hidden' }}
          onBlur={(e) => { const to = e.relatedTarget as Node | null; if (to && !body.current?.contains(to) && !box.current?.contains(to)) setOpen(false) }}>
          {children(() => { setOpen(false); box.current?.querySelector<HTMLElement>(':scope > button')?.focus({ preventScroll: true }) })}
        </div>, box.current?.closest('.kar, .np') || document.body)}
    </div>
  )
}
