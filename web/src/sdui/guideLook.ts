// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// How a guide's look is put on the page. Its colours and proportions are witty-screens' (guideLook, in the frame's
// WebAssembly), so every app draws the same; here they become the CSS variables sdui.css draws a guide with.

import type { GuideLook, GuidePreview } from './screens.ts'

export type GuideShape = {
  name: string; rows: number[]; column: number[]; preview: number; tall: number; left: boolean; art: boolean; details: boolean; rowHighlight: boolean
  family: string; numbers: string; capitals: boolean; weight: number; corner: string; edges: string; rule: number; stripes: boolean; title: string
  titleWeight?: number; titleScale?: number; titleFamily?: string; split?: boolean; plate?: boolean; doubleRule?: boolean; flat?: boolean
  numberBlocks?: boolean; accentWords?: boolean; clock?: 'none' | 'big'; clockSide?: 'start' | 'end'; clockStyle?: 'type' | 'digits' | 'blocks'
  focus?: 'ring' | 'fill' | 'invert'; focusWidth?: number; progress?: 'bar' | 'blocks' | 'line'; motionMs?: number
}
export type DrawnLook = { shape: GuideShape; tones: Record<string, string> }

const FAMILY: Record<string, string> = { narrow: '"Witty Narrow", "Arial Narrow", sans-serif', mono: '"Witty Mono", monospace', serif: '"Witty Serif", serif' }
const FACES: Record<string, string> = { plain: 'body', narrow: 'narrow', mono: 'mono', serif: 'serif' }
const ROLES: Record<string, string> = { pageTitle: 'var(--sdui-text-pageTitle)', title: 'var(--sdui-text-title)' }
const CORNERS: Record<string, string> = { slot: 'var(--r-sm)', card: 'var(--radius)' }
const kebab = (s: string) => s.replace(/[A-Z]/g, (c) => '-' + c.toLowerCase())

/** The variables of a guide drawn in a look, on a phone (0), a desktop (1) or a television (2). */
export function lookVars({ shape, tones }: DrawnLook, look: GuideLook | undefined, device: 0 | 1 | 2, highContrast: boolean): Record<string, string> {
  const vars: Record<string, string> = {}
  const t = highContrast ? { ...tones, soft: tones.text, cellSoft: tones.cellText, liveSoft: tones.liveText } : tones
  for (const [name, colour] of Object.entries(t)) vars['--g-' + kebab(name)] = colour
  const face = FACES[look?.typeface || '']
  vars['--g-family'] = FAMILY[face || shape.family] || 'inherit'
  vars['--g-numbers'] = FAMILY[face || shape.numbers] || 'inherit'
  vars['--g-weight'] = String(shape.weight)
  vars['--g-corner'] = CORNERS[shape.corner] || '0px'
  vars['--g-rule'] = shape.rule + 'px'
  const role = ROLES[shape.title] || ROLES.title, scale = device ? shape.titleScale ?? 1 : 1
  vars['--g-title'] = scale === 1 ? role : `calc(${role} * ${Math.round(scale * 100) / 100})`
  vars['--g-title-weight'] = String(shape.titleWeight ?? 700)
  vars['--g-title-family'] = FAMILY[face || shape.titleFamily || ''] || 'inherit'
  vars['--g-focus-width'] = (shape.focusWidth ?? 2) + 'px'
  if (shape.motionMs !== undefined) vars['--g-motion'] = shape.motionMs + 'ms'
  // witty-screens has already made the rows lower or higher for the density chosen.
  vars['--g-row'] = shape.rows[device] + 'px'
  vars['--g-column'] = shape.column[device] + 'px'
  vars['--g-tall'] = String(shape.tall)
  return vars
}

/** How wide the preview asks to be: the width chosen, else its shape's share. sdui.css keeps it within the page's room. */
export function previewWide(shape: GuideShape | undefined, set: Pick<GuidePreview, 'width'>, narrow: boolean): string {
  if (set.width) return `calc(${set.width}px * var(--sdui-pt, 1))`
  if (narrow) return shape?.name === 'compact' ? '60%' : '100%'
  return Math.round((shape?.preview ?? 0.38) * 100) + '%'
}

/** The preview's side: what was chosen, else the shape's own. */
export const previewLeft = (shape: GuideShape | undefined, look: GuideLook | undefined): boolean => (look?.side ? look.side === 'left' : !!shape?.left)

/** Which of a slot's lines is drawn under its title. */
export function secondLine(shape: Pick<GuideShape, 'details'> | undefined, look: GuideLook | undefined): 'details' | 'subtitle' | null {
  // Episode names off means one line, whatever the shape draws under a title.
  if (look?.episodes === false) return null
  return shape?.details ? 'details' : 'subtitle'
}
