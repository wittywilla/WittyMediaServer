// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Controls that step out of the way when nothing is being done, and come back as soon as something is. A mouse, a key
// or a wheel brings them back; focus on one of them keeps them; a finger's tap on the bare screen shows or hides them.
// Where they start hidden (a television, a phone), the first press only brings them back (Back still goes back).
import { useEffect, useRef, useState, type RefObject } from 'react'

export const IDLE_MS = 4000

export function useIdle(root: RefObject<HTMLElement | null>, on: boolean, startHidden: boolean) {
  const [idle, setIdle] = useState(on && startHidden)
  const now = useRef(idle)
  now.current = idle
  useEffect(() => {
    const el = root.current
    if (!on || !el) { setIdle(false); return }
    let timer = 0
    const busy = () => { const at = document.activeElement; return !!at && at !== el && el.contains(at) && at.matches(':focus-visible') }
    const quiet = () => { if (busy()) timer = window.setTimeout(quiet, IDLE_MS); else setIdle(true) }
    const wake = () => { setIdle(false); window.clearTimeout(timer); timer = window.setTimeout(quiet, IDLE_MS) }
    const pointer = (e: PointerEvent) => {
      if (e.pointerType !== 'touch') { wake(); return }
      if (e.type !== 'pointerdown') return
      if (!now.current && !(e.target as Element).closest?.('button, input, select, a, label, [role="slider"], [role="menu"]')) { window.clearTimeout(timer); setIdle(true) } else wake()
    }
    const key = (e: KeyboardEvent) => {
      const back = e.key === 'Escape' || e.key === 'GoBack' || e.key === 'BrowserBack'
      if (startHidden && now.current && !back && !e.ctrlKey && !e.metaKey && !e.altKey) { e.preventDefault(); e.stopImmediatePropagation() }
      wake()
    }
    const focus = (e: FocusEvent) => { if (e.target !== el && el.contains(e.target as Node)) wake() }
    el.addEventListener('pointermove', pointer, { passive: true })
    el.addEventListener('pointerdown', pointer, { passive: true })
    el.addEventListener('wheel', wake, { passive: true })
    el.addEventListener('focusin', focus)
    window.addEventListener('keydown', key, true)
    // Hidden from the start stays hidden until something is done; anything else counts down.
    if (!now.current) wake()
    return () => {
      window.clearTimeout(timer)
      el.removeEventListener('pointermove', pointer)
      el.removeEventListener('pointerdown', pointer)
      el.removeEventListener('wheel', wake)
      el.removeEventListener('focusin', focus)
      window.removeEventListener('keydown', key, true)
    }
  }, [root, on, startHidden])
  return on && idle
}
