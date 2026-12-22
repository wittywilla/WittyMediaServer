// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// In the page: every piece of visible text whose first strong letter is left to right, checked on screen.
export const CHECK = `(() => {
  const L = /[A-Za-z\\u00C0-\\u024F\\u0370-\\u03FF\\u0400-\\u04FF]/
  const R = /[\\u0590-\\u08FF\\uFB1D-\\uFDFF\\uFE70-\\uFEFF]/
  const firstStrong = (s) => { for (const c of s) { if (L.test(c)) return 'L'; if (R.test(c)) return 'R' } return '' }
  const out = []
  const where = (el) => { const parts = []; for (let e = el; e && e !== document.body && parts.length < 3; e = e.parentElement) parts.unshift(e.tagName.toLowerCase() + (typeof e.className === 'string' && e.className ? '.' + e.className.trim().split(' ').filter(Boolean).join('.') : '')); return parts.join(' > ') }
  const walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT)
  const range = document.createRange()
  const box = (node, i, n) => { range.setStart(node, i); range.setEnd(node, i + n); return range.getClientRects()[0] }
  for (let node = walk.nextNode(); node; node = walk.nextNode()) {
    const text = node.data
    const trimmed = text.trim()
    // Text with right-to-left letters in it is the app's own words, translated (partly, until a translation is done).
    if (trimmed.length < 2 || firstStrong(trimmed) !== 'L' || R.test(trimmed)) continue
    const el = node.parentElement
    if (!el || el.closest('script, style, input, textarea, svg, code, pre, [aria-hidden="true"]:not(.sdui-frame-paint), [hidden]')) continue
    const cs = getComputedStyle(el)
    if (cs.visibility === 'hidden' || cs.display === 'none') continue
    const whole = el.getBoundingClientRect()
    if (whole.width < 2 || whole.height < 2 || whole.bottom < 0 || whole.top > innerHeight * 3) continue
    // The first and last characters that show: not spaces, nor the invisible marks that isolate text.
    const shown = (c) => !/[\\s\\u200e\\u200f\\u202a-\\u202e\\u2066-\\u2069]/.test(c)
    let start = 0
    while (start < text.length && !shown(text[start])) start++
    let end = text.length - 1
    while (end > start && !shown(text[end])) end--
    // Only text that has digits or marks that the rules could move: plain words read the same either way.
    if (!/[\\d\\-_.()[\\]:/·]/.test(trimmed)) continue
    const a = box(node, start, 1), b = box(node, end, 1)
    if (!a || !b) continue
    const oneLine = Math.abs(a.top - b.top) < a.height / 2
    if (oneLine && a.left > b.right + 0.5) out.push({ what: 'reordered', text: trimmed.slice(0, 120), where: where(el) })
    // Cut with an ellipsis: its start has to be the part that shows.
    let cut = el
    while (cut && cut !== document.body && getComputedStyle(cut).textOverflow !== 'ellipsis') cut = cut.parentElement
    if (cut && cut !== document.body && cut.scrollWidth > cut.clientWidth + 1) {
      const r = cut.getBoundingClientRect()
      if (a.left < r.left - 1 || a.right > r.right + 1) out.push({ what: 'cut at its start', text: trimmed.slice(0, 120), where: where(cut) })
    }
  }
  return out
})()`
