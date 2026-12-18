// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Reads the frame the browser drew back, in the form of a golden frame's layout (NormalisedFrame, frames.json): where
// the page sits inside it, where its regions are, and what can be selected in it, in the order focus meets it.
import type { NormalisedEntry, NormalisedFrame } from '../../src/sdui/screens'

const box = (e: Element) => { const r = e.getBoundingClientRect(); return [r.x, r.y, r.width, r.height].map(Math.round) }

export function readFrame(root: Element, page: Element): NormalisedFrame {
  const r = page.getBoundingClientRect()
  const insets = [r.top, innerWidth - r.right, innerHeight - r.bottom, r.left].map(Math.round)
  const parts = [...root.querySelectorAll('[data-frame-region]')].map((e) => ({ id: e.getAttribute('data-frame-region') || '', rect: box(e) }))
  const counted = new Map<string, number>()
  const entries = [...root.querySelectorAll<HTMLElement>('.sdui-frame-stop')].map((e) => {
    const group = e.dataset.frameGroup || ''
    const order = (counted.get(group) || 0) + 1
    counted.set(group, order)
    const a = e as unknown as { computedRole?: string; computedName?: string }
    const out: NormalisedEntry = { node: e.dataset.frameNode || '', group, order }
    if (e.dataset.framePart) out.part = e.dataset.framePart
    out.role = a.computedRole || e.getAttribute('role') || (e.tagName === 'A' ? 'link' : 'button')
    out.label = a.computedName ?? e.getAttribute('aria-label') ?? ''
    if (e.hasAttribute('aria-current')) out.selected = true
    if (e.hasAttribute('aria-expanded')) out.expanded = e.getAttribute('aria-expanded') === 'true'
    return out
  })
  return { insets, parts, entries }
}
