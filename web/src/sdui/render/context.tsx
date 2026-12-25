// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { createContext, use, useContext } from 'react'
import type { Device } from '../device'
import type { View, ViewOf } from '../model'
import type { Action, ActionButton, Document, Layout, Node } from '../screens'

// What every drawn component can ask of the page it is on.
export type PageCtx = {
  doc: Document
  layout: Layout
  device: Device
  tv: boolean
  touch: boolean
  reducedMotion: boolean
  // One point on this screen, in CSS pixels: a television's canvas is 1920 points wide
  // whatever the window is.
  pt: number
  // A static drawing with nothing to press: the editor's preview.
  inert?: boolean
  // Carries an action out. A command says whether the server answered it, for what waits on it: a control goes back as it was when it didn't.
  act: (a: Action | undefined, from?: View) => void | Promise<boolean>
  // More of a section's items: its next page, a season's episodes, or another try.
  // now: a person asked (Retry), so a section that failed is asked at once, whatever its back-off.
  more: (sectionId: string, url?: string, replace?: boolean, now?: boolean) => void
  busy: (sectionId: string) => boolean
  failed: (sectionId: string) => boolean
  setQuery: (change: Record<string, string>) => void
  columns: (gridId: string, n: number) => void
  menu: (card: ViewOf<'Card'>, at: { x: number; y: number }) => void
}

export const Ctx = createContext<PageCtx>(null!)
export const usePage = () => useContext(Ctx)

// What a card needs to be pressed, kept apart from the page: the page changes with every page of
// a grid's items, and every card reading it was drawn again each time (#643). The page gives this
// once; its act and menu always reach the page's latest handlers. Where nothing gives it (another
// renderer of the same components), it is read from the page.
export type PressCtx = { act: PageCtx['act']; menu: PageCtx['menu']; inert: boolean; externalLinks?: boolean }
export const PressContext = createContext<PressCtx | null>(null)
export function usePress(): PressCtx {
  const given = useContext(PressContext)
  if (given) return given
  const page = use(Ctx) // read only when nothing gave the press context (use, unlike useContext, may be)
  return { act: page.act, menu: page.menu, inert: !!page.inert, externalLinks: page.layout.externalLinks }
}

export const px = (points: number, pt: number) => Math.round(points * pt * 100) / 100 + 'px'

// drawn: what marks the element a node is drawn as: its name and type, for what finds it on the page (focus, the
// conformance check in web/tests/screens), and its theme scope. Its texts are marked data-part.
export const drawn = (view: Pick<View, 'id' | 'type' | 'scope' | 'cardStyle'>) => ({ 'data-node': view.id, 'data-type': view.type, 'data-scope': view.scope, 'data-card-style': view.cardStyle })

// focusOf: a place focus can be, and whether the page starts there.
export const focusOf = (node: Pick<Node, 'id' | 'focus'>) => ({ 'data-sdui-focus': node.focus ? node.id : undefined, 'data-focus-default': node.focus?.default ? '' : undefined })

// stop: a thing with buttons of its own (a spotlight, a title's header, the filters) that the page's focus order names.
export const stop = (view: Pick<View, 'id' | 'node'>) => ({ 'data-sdui-stop': view.id, ...focusOf(view.node), 'data-sdui-section': view.id })

/** On a television's Home, the greeting's own buttons ("What shall we watch?") and the section they stand in: beside a
    spotlight's buttons, or at the end of the first list's heading. */
export const GreetingButtons = createContext<{ at: string; buttons: ActionButton[] } | null>(null)

/** What the app puts on the search page after its filters (the best result): the filters give it a place to stand. */
export const AfterSearch = createContext<((el: HTMLElement | null) => void) | null>(null)
/** And what it puts after all the results, above the page's "Ask for it" (the settings found). */
export const BeforeAsk = createContext<((el: HTMLElement | null) => void) | null>(null)
