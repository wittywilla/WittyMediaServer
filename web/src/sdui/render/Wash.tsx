// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useLayoutEffect, useState, type RefObject } from 'react'
import { colourOf, over, washColour, type Rgb } from '../wash'

// The wash's colour for what `ref` draws, against the theme's own ground and words as they are now; worked out again
// when the theme changes. null: no wash (not asked for, no colour, or the words could not bear it). Whether it shows for a
// person who asked for more contrast or less transparency is the style sheet's (data.css).
// `part` is what inside it stands on a ground of its own (a banner's box).
export function useWash(ref: RefObject<HTMLElement | null>, accent: string | undefined, on: boolean, part?: string): string | null {
  const [wash, setWash] = useState<string | null>(null)
  useLayoutEffect(() => {
    const el = ref.current
    if (!el || !on || !accent) { setWash(null); return }
    const read = () => {
      // A theme's colour may be written any way: a passing element has the browser work it out.
      const probe = el.appendChild(document.createElement('i'))
      const token = (name: string): Rgb | null => { probe.style.color = `var(${name})`; return colourOf(getComputedStyle(probe).color) }
      const page = token('--bg'), text = token('--fg'), soft = token('--fg-2')
      probe.remove()
      const own = colourOf(getComputedStyle((part && el.querySelector(part)) || el).backgroundColor)
      setWash(page && text && soft ? washColour(accent, own ? over(own, page) : page, [text, soft]) : null)
    }
    read()
    const seen = new MutationObserver(read)
    seen.observe(document.documentElement, { attributes: true, attributeFilter: ['style', 'data-theme', 'data-experience'] })
    return () => seen.disconnect()
  }, [ref, accent, on, part])
  return wash
}
