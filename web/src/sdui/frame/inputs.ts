// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What witty-screens' Frame needs from the page besides the menu: the theme in use, in the form of a theme's
// theme.json, read back from the colours the page draws with (so a module's tint, a custom theme and the device's
// light or dark are all in it), and a way to measure one line of text in the letters the page draws with.

import type { Menu } from '../screens'

// A theme's colour tokens and the CSS variables the server's theme.css sets for them.
const TOKENS: Record<string, string> = {
  bg: 'bg', bg2: 'bg-2', bg3: 'bg-3', bg4: 'bg-4', fg: 'fg', fg2: 'fg-2', fg3: 'fg-3',
  accent: 'accent', accentHover: 'accent-2', accentFg: 'accent-fg', accentText: 'accent-text', brandAccent: 'brand-accent',
  danger: 'danger', ok: 'ok', warn: 'warn', border: 'border', borderStrong: 'border-strong', controlLine: 'control-line',
  hover: 'hover', pressed: 'pressed', accentSoft: 'accent-soft', accentLine: 'accent-line', okSoft: 'ok-soft',
  warnSoft: 'warn-soft', dangerSoft: 'danger-soft', focus: 'focus', onImage: 'on-image', scrim: 'scrim', overlay: 'overlay',
}

const hex = (n: number) => Math.round(Math.max(0, Math.min(255, n))).toString(16).padStart(2, '0')

// A computed colour ("rgb(1, 2, 3)", "rgba(1, 2, 3, 0.5)" or "color(srgb 0.1 0.2 0.3 / 0.5)") as #rrggbbaa.
export function toHex(css: string): string | null {
  const rgb = /^rgba?\(\s*([\d.]+)[,\s]+([\d.]+)[,\s]+([\d.]+)(?:[,\s/]+([\d.]+%?))?\s*\)$/.exec(css)
  if (rgb) {
    const a = rgb[4] === undefined ? 1 : rgb[4].endsWith('%') ? parseFloat(rgb[4]) / 100 : parseFloat(rgb[4])
    return '#' + hex(+rgb[1]) + hex(+rgb[2]) + hex(+rgb[3]) + hex(a * 255)
  }
  const srgb = /^color\(srgb\s+([\d.]+)\s+([\d.]+)\s+([\d.]+)(?:\s*\/\s*([\d.]+%?))?\s*\)$/.exec(css)
  if (srgb) {
    const a = srgb[4] === undefined ? 1 : srgb[4].endsWith('%') ? parseFloat(srgb[4]) / 100 : parseFloat(srgb[4])
    return '#' + hex(+srgb[1] * 255) + hex(+srgb[2] * 255) + hex(+srgb[3] * 255) + hex(a * 255)
  }
  return null
}

// The theme the frame is painted in: the colours `at` (the app, or a module's part of it) is drawn with now.
export function themeJson(at: Element = document.documentElement): string {
  const probe = document.createElement('i')
  probe.style.display = 'none'
  at.appendChild(probe)
  const colors: Record<string, string> = {}
  for (const [token, name] of Object.entries(TOKENS)) {
    probe.style.color = ''
    probe.style.color = `var(--${name}, transparent)`
    // A token the theme doesn't set is left to the frame's own default.
    const c = getComputedStyle(at).getPropertyValue('--' + name).trim() ? toHex(getComputedStyle(probe).color) : null
    if (c) colors[token] = c
  }
  probe.remove()
  const css = getComputedStyle(at)
  const num = (name: string, fallback: number) => { const v = parseFloat(css.getPropertyValue(name)); return Number.isFinite(v) ? v : fallback }
  const radius = num('--radius', 10)
  return JSON.stringify({
    colors,
    shape: { radius, card: radius, button: radius, field: radius, row: radius, focusWidth: num('--focus-width', 2), focusOffset: num('--focus-offset', 2), focusScale: num('--focus-scale', 1) },
    type: { weights: { body: 400, medium: 500, strong: 600, heading: 650 } },
  })
}

// How wide one line is, in the letters the page draws with: the frame asks nothing else (Frame's TextMeasure).
// Inter is the app's own (styles.css); the frame waits for it, so that what fits on a bar is what the eye sees fit.
let canvas: CanvasRenderingContext2D | null = null
// A guide's own typefaces are asked for by family; the frame itself uses only Inter.
export const FAMILIES: Record<string, string> = { narrow: '"Witty Narrow"', mono: '"Witty Mono"', serif: '"Witty Serif"' }
export function measure(text: string, size: number, weight: number, family = 'body'): number {
  canvas ||= document.createElement('canvas').getContext('2d')
  if (!canvas) return text.length * size * 0.55
  // The whole list the words are drawn with: Inter alone has no Hebrew, Arabic or Japanese, and a box measured in
  // another letter than the one drawn cuts the word short.
  canvas.font = `${weight} ${size}px ${FAMILIES[family] || getComputedStyle(document.documentElement).getPropertyValue('--font').trim() || 'Inter'}`
  return canvas.measureText(text).width
}

// Inter, at the weights the frame sets, loaded before anything is measured.
export async function lettersReady(): Promise<void> {
  try { await Promise.all([400, 500, 600, 650, 700].map((w) => document.fonts.load(`${w} 16px Inter`))) } catch { /* measured with what there is */ }
}

// How much larger than usual the person reads: the browser's own text size, as the page's own words grow with it. A
// television's text is sized for the screen (tvmode.css), so there it is always 1.
export function textScale(): number {
  const root = document.documentElement
  if (root.classList.contains('tv-mode')) return 1
  const size = parseFloat(getComputedStyle(root).fontSize)
  return size > 0 ? Math.round((size / 16) * 100) / 100 : 1
}

// The person's own settings, as the frame lays out for them.
export function windowJson(rightToLeft: boolean, textScale = 1): string {
  const m = (q: string) => typeof matchMedia === 'function' && matchMedia(q).matches
  // Something wider than a phone's screen makes the browser count a wider window for as long as it is there.
  const screen = document.documentElement.clientWidth
  const part = navigator.maxTouchPoints > 0 && screen > 0 && innerWidth > screen ? screen / innerWidth : 1
  return JSON.stringify({
    width: Math.round(innerWidth * part), height: Math.round(innerHeight * part), insets: [0, 0, 0, 0], textScale, rightToLeft,
    reduceMotion: m('(prefers-reduced-motion: reduce)'), highContrast: m('(prefers-contrast: more)'), boldText: false,
  })
}

// The entry of the menu the address is in: the one whose route is the address or a parent of it, the longest.
export function currentEntry(menu: Menu | null, pathname: string): string {
  let best = '', len = -1
  for (const e of menu?.items || []) {
    const r = e.route.split('?')[0]
    if (!r) continue
    const hit = r === '/' ? pathname === '/' : pathname === r || pathname.startsWith(r + '/')
    if (hit && r.length > len) { best = e.id; len = r.length }
  }
  return best
}

// The menu as this device arranges it (the device's own menu options, kept here until the server's Personal holds
// them, parity LAY-228): its overflow, and its entries grouped into Watch, Listen, Read and Play. Frame draws both.
export function arrangedMenu(menu: Menu, prefs: { grouped?: boolean; overflow?: 'more' | 'scroll' }, groupOf: (id: string) => string, say: (group: string) => string): Menu {
  const items = prefs.grouped ? menu.items.map((e) => { const g = groupOf(e.id); return g ? { ...e, group: say(g) } : e }) : menu.items
  return { ...menu, items, overflow: prefs.overflow || menu.overflow }
}
