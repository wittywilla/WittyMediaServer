// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The wash of a header or a banner that asks for one (`ambient`): the cover's main colour, faint over the ground, as
// strong as leaves the words on it their contrast and never more than 16% (the SDK's own drawing, stage.rs `wash`).
// Plain numbers in and out, so it is tested beside this file.

export type Rgb = [number, number, number, number]

/** A colour as the browser or a theme writes it: #rgb, #rrggbb, #rrggbbaa, rgb()/rgba(), color(srgb …). */
export function colourOf(text: string): Rgb | null {
  const s = text.trim()
  const hex = /^#([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i.exec(s)?.[1]
  if (hex) {
    const full = hex.length === 3 ? hex.replace(/./g, '$&$&') : hex
    const n = (i: number) => parseInt(full.slice(i, i + 2), 16)
    return [n(0), n(2), n(4), full.length === 8 ? n(6) / 255 : 1]
  }
  const srgb = /^color\(srgb\s+/.test(s)
  if (!srgb && !/^rgba?\(/.test(s)) return null
  const parts = s.slice(s.indexOf('(') + 1, -1).replace(/^srgb\s+/, '').split(/[\s,/]+/).filter(Boolean).map(Number)
  if (parts.length < 3 || parts.some((x) => !Number.isFinite(x))) return null
  const k = srgb ? 255 : 1
  return [parts[0] * k, parts[1] * k, parts[2] * k, parts[3] ?? 1]
}

/** `top` laid over an opaque ground. */
export const over = (top: Rgb, ground: Rgb): Rgb => {
  const a = top[3]
  return [0, 1, 2].map((i) => top[i] * a + ground[i] * (1 - a)).concat(1) as Rgb
}

const light = (c: Rgb) => {
  const [r, g, b] = c.slice(0, 3).map((v) => { const x = v / 255; return x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4 })
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}
export const contrast = (a: Rgb, b: Rgb): number => {
  const [x, y] = [light(a), light(b)]
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05)
}

const STRENGTHS = [0.16, 0.12, 0.08, 0.04]

/** The wash at the top, as a CSS colour; null where even the faintest would cost the words their contrast. */
export function washColour(accent: string | undefined, ground: Rgb, inks: Rgb[]): string | null {
  const own = /^#[0-9a-f]{6}$/i.test(accent || '') ? colourOf(accent!) : null
  if (!own) return null
  // Words keep what they need (4.5 to 1), or all they had where a theme gives them less.
  const a = STRENGTHS.find((s) => {
    const on = over([own[0], own[1], own[2], s], ground)
    return inks.every((ink) => contrast(ink, on) >= Math.min(contrast(ink, ground), 4.5))
  })
  return a ? `rgb(${own[0]} ${own[1]} ${own[2]} / ${a})` : null
}
