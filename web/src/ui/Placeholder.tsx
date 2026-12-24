// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import type { CSSProperties } from 'react'
import { avatarColor } from './avatarColor'

// A colour of its own for something without a real poster: worked out from its
// title, so it never changes.
export const artHue = (title: string) => {
  let h = 0
  for (const c of title) h = (h * 31 + c.charCodeAt(0)) % 360
  return h
}

// The ground of that colour, dark enough for white words.
export const artGround = (title: string) => {
  const h = artHue(title)
  return `linear-gradient(155deg, hsl(${h} 32% 28%), hsl(${(h + 40) % 360} 38% 15%))`
}

// Artwork for something without a picture: a colour of its own, worked out from the
// title, so it never changes, with the title on it (or label, a short word for the art alone,
// such as a console's name), so a cover without a picture still says what it is. The colour
// is dark enough for white words. On a phone it's the title's avatar colour (the same in
// every app), as a poster would have (styles.css).
export function Placeholder({ title, label }: { title: string; label?: string }) {
  return (
    <div className={'ph art-ph' + (label ? ' labelled' : '')} style={{ '--ph-art': artGround(title), '--ph': avatarColor(title) } as CSSProperties} aria-hidden="true">
      <b>{label || title}</b>
    </div>
  )
}
