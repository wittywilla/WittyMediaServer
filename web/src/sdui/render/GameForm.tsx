// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A game's cover in the form of the thing it came on: a cartridge, a disc case, a tape. The outlines and where the
// picture sits are the ones the shared renderer draws for the apps (witty-screens, stage/casing.rs), in a box 100 wide
// and 1000/7 high. It is a thing, not text: never mirrored.
import type { CSSProperties, ReactNode } from 'react'
import './game-form.css'

const HIGH = 1000 / 7
type Form = { outline: string; label: [number, number, number, number] }

const at = (points: [number, number][]) => 'polygon(' + points.map(([x, y]) => `${x}% ${+(y / HIGH * 100).toFixed(2)}%`).join(', ') + ')'
const form = (points: [number, number][], label: Form['label']): Form => ({ outline: at(points), label })
const whole: [number, number][] = [[0, 0], [100, 0], [100, HIGH], [0, HIGH]]

export const FORMS: Record<string, Form> = {
  cartridge: form([[0, 4], [4, 0], [96, 0], [100, 4], [100, 131], [90, 131], [90, HIGH], [10, HIGH], [10, 131], [0, 131]], [7, 13.5, 86, 112.5]),
  'cartridge-wide': form([[0, 3], [3, 0], [97, 0], [100, 3], [100, 98], [90, 108], [90, HIGH], [10, HIGH], [10, 108], [0, 98]], [14, 8, 72, 127]),
  'cartridge-notched': form([[0, 3], [3, 0], [88, 0], [88, 7], [100, 7], [100, 134], [93, HIGH], [3, HIGH], [0, 139]], [8, 14.5, 84, 118.5]),
  card: form([[0, 3], [3, 0], [78, 0], [100, 22], [100, HIGH], [0, HIGH]], [6, 24, 88, 98]),
  disc: form([[0, 0], [94, 0], [94, 46], [99, 58], [100, 71], [99, 84], [94, 96], [94, HIGH], [0, HIGH]], [9.5, 0, 84.5, HIGH]),
  box: form([[0, 7], [11, 0], [100, 0], [100, HIGH - 7], [89, HIGH], [0, HIGH]], [0, 15, 89, HIGH - 15]),
  tape: form(whole, [7, 7, 86, 81]),
  marquee: form([[0, 0], [100, 0], [100, 23], [93, 29], [93, 101], [100, 110], [100, 120], [91, 126], [91, HIGH], [9, HIGH], [9, 126], [0, 120], [0, 110], [7, 101], [7, 29], [0, 23]], [14, 32, 72, 66]),
  floppy: form([[0, HIGH - 118], [90, HIGH - 118], [100, HIGH - 108], [100, HIGH], [0, HIGH]], [9, HIGH - 76, 82, 72]),
}

export function GameForm({ name, colour, children }: { name: string; colour?: string; children: ReactNode }) {
  const f = FORMS[name]
  const [x, y, w, h] = f.label
  const label: CSSProperties = { left: `${x}%`, top: `${y / HIGH * 100}%`, width: `${w}%`, height: `${h / HIGH * 100}%` }
  const own = colour && /^#[0-9a-f]{6}$/i.test(colour) ? colour : undefined
  return (
    <div className={'sdui-form-case is-' + name} dir="ltr" style={own ? { '--case': own } as CSSProperties : undefined}>
      <div className="case-body" style={{ clipPath: f.outline }} aria-hidden="true" />
      <div className="case-label" style={label}>{children}</div>
      <span className="case-extra" aria-hidden="true" />
    </div>
  )
}
