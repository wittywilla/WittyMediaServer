// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useRef } from 'react'
import { useLocation } from 'react-router-dom'

/** Goes to the element the address names (#id) once the page has been read, and puts the keyboard on it. */
export function useHashTarget(ready: boolean) {
  const { hash } = useLocation()
  const gone = useRef('')
  useEffect(() => {
    if (!ready || !hash || gone.current === hash) return
    const frame = requestAnimationFrame(() => {
      const el = document.getElementById(decodeURIComponent(hash.slice(1)))
      if (!el) return
      gone.current = hash
      const fold = el.closest('details')
      if (fold) fold.open = true
      el.scrollIntoView({ block: 'center', behavior: window.matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' })
      const control = el.querySelector<HTMLElement>('input, select, textarea, button, a[href], summary')
      control?.focus({ preventScroll: true })
    })
    return () => cancelAnimationFrame(frame)
  }, [ready, hash])
}
