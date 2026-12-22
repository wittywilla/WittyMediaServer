// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { Fragment } from 'react'
import { partStyle, type StyledPart } from '../brandStyle.ts'

/**
 * The server's name drawn in its parts, each in its colour. Screen readers get it whole. It wraps at spaces and between
 * coloured parts, never inside one, unless `oneLine`. Both apps draw the name with this, so it looks the same in each.
 */
export function BrandText({ name, parts, oneLine, title }: { name: string; parts: StyledPart[]; oneLine?: boolean; title?: string }) {
  const joined = (i: number) => !oneLine && i > 0 && !/\s$/u.test(parts[i - 1].text) && !/^\s/u.test(parts[i].text)
  return (
    <span className="brand-name">
      <span className="sr-only">{name}</span>
      <span aria-hidden="true" title={title}>{parts.map((p, i) => {
        // The accent is drawn by the theme's CSS for <b>; every other colour by its own style.
        const bold = p.bold ? { fontWeight: '700' } : undefined
        if (p.accent || p.color?.kind === 'accent') return <Fragment key={i}>{joined(i) && <wbr />}<b style={bold}>{p.text}</b></Fragment>
        const style = partStyle(p.color) || bold ? { ...partStyle(p.color), ...bold } : undefined
        return <Fragment key={i}>{joined(i) && <wbr />}{style ? <span className="brand-part" style={style}>{p.text}</span> : p.text}</Fragment>
      })}</span>
    </span>
  )
}
