// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The document of the window's page, as the frame is handed it (Frame::scene, page, cornerAt and pick): the server's
// JSON, or '' with no server-drawn page. The page screen writes it (useFramePage; never for a page in a layer), the
// frame reads it. It is written out again only when a part the frame reads is another object: a row filling in or
// more cards arriving leaves those as they were, and costs nothing (pageDocument.test.mjs).

import { useEffect, useSyncExternalStore } from 'react'
import type { Document } from '../screens.ts'

type Say = (text: string) => string
const same = (text: string) => text

// What witty-screens' frame.rs reads: which page, how it is laid out, its regions, and the page's own dock.
const partsOf = (d: Document): unknown[] => [d.page.id, d.layout, d.regions, d.root.children?.find((n) => n.type === 'Dock')]

// The words of the status bar and the system dock, which the frame draws, in this person's language.
function worded(d: Document, say: Say): Document {
  const r = d.regions
  if (!r) return d
  return { ...d, regions: { ...r, statusBar: r.statusBar?.map((s) => (s.text ? { ...s, text: say(s.text) } : s)), systemDock: r.systemDock?.map((e) => ({ ...e, label: say(e.label) })) } }
}

let json = ''
let parts: unknown[] = []
const listeners = new Set<() => void>()

export function setFrameDocument(d: Document | null | undefined, say: Say = same) {
  const next = d ? partsOf(d) : []
  if (next.length === parts.length && next.every((p, i) => p === parts[i])) return
  parts = next
  const written = d ? JSON.stringify(worded(d, say)) : ''
  if (written === json) return
  json = written
  listeners.forEach((l) => l())
}

export const frameDocument = () => json
export const watchFrameDocument = (l: () => void) => { listeners.add(l); return () => { listeners.delete(l) } }

// Said by the page on screen, and taken away when it goes. null: it has none yet. undefined: not the window's page (one
// in a layer), which says nothing and takes nothing away from the page under it.
export function useFramePage(doc: Document | null | undefined, say?: Say) {
  const own = doc !== undefined
  useEffect(() => { if (doc !== undefined) setFrameDocument(doc, say) }, [doc, say])
  useEffect(() => { if (own) return () => setFrameDocument(undefined) }, [own])
}

export const useFrameDocument = () => useSyncExternalStore(watchFrameDocument, frameDocument, () => '')

/** Whether the page has a dock with something to press: one that only names the keys is always at the foot. */
export function dockHasButtons(docJson: string): boolean {
  if (!docJson) return false
  const d = JSON.parse(docJson) as { root?: { children?: { type: string; children?: { type: string }[] }[] } }
  return !!d.root?.children?.find((n) => n.type === 'Dock')?.children?.some((n) => n.type === 'Button')
}
