// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What a server answers with beside a document: changes to a page, more of a section's items, the menu (all generated,
// in screens.ts), and what a profile changed about a page, which the app sends back (written out here: WittyModule
// generates no TypeScript for it yet; it is model.rs's Personal).

export type { ExperienceChoice, Menu, MenuDrawer, MenuEntry, MenuView, Patch, PatchOp, SectionItems } from './screens.ts'

/** What a profile changed about one page, or about the menu. */
export type Personal = {
  order?: string[]; hidden?: string[]; pinned?: string[]; density?: string
  cardSize?: Record<string, string>; defaultTab?: Record<string, string>
  /** How a section is shown, by its ID: grid or list for a Grid, cards or list for a SeasonList, cases, carts or spines for games. */
  view?: Record<string, string>
  /** The menu, on a television: the IDs of libraries added to the top menu, in order. */
  top?: string[]
  /** The menu: entries under group headings. */
  grouped?: boolean
  /** The menu: entries past what fits go under More (more) or scroll (scroll); empty is the look's. */
  overflow?: string
}
