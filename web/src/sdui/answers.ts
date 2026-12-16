// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What a server answers with beside a document: changes to a page, more of a section's items, the menu, and a
// profile's arrangement. They are the Rust types of the same names in WittyModule (crates/witty-screens: diff.rs,
// nav.rs, model.rs), written out here because `witty screens gen` makes no TypeScript for them yet.
// The document itself is in screens.ts, which is generated.

import type { ComponentProps, Node, Option, PersonalInfo, Shell } from './screens.ts'

/** One change. `path` is `#id`, `#parent/children/n`, or `/field` for a field of the document. */
export type Patch = { op: 'add' | 'remove' | 'replace' | 'move'; path: string; from?: string; node?: Node; value?: unknown }

/** A further page of a section's items. Its props are those that changed. */
export type SectionItems = {
  version: number; section: string; items?: Node[]; next?: string; replace?: boolean; state?: string
  props?: Partial<ComponentProps['Shelf'] & ComponentProps['Grid'] & ComponentProps['SeasonList'] & ComponentProps['TrackList'] & ComponentProps['Credits']>
}

/** What a profile changed about one page, or about the menu. */
export type Personal = {
  order?: string[]; hidden?: string[]; pinned?: string[]; density?: string
  cardSize?: Record<string, string>; defaultTab?: Record<string, string>
  /** How a section is shown, by its ID: grid or list for a Grid, cards or list for a SeasonList. */
  view?: Record<string, string>
}

export type MenuView = { id: string; label: string; icon: string; route: string; params?: Record<string, string> }
export type MenuDrawer = { title: string; icon: string; views: MenuView[]; count?: number }
export type MenuEntry = {
  id: string; label: string; icon: string; kind: 'page' | 'native'; route: string; placement: 'primary' | 'more' | 'end'
  page?: string; params?: Record<string, string>; screen?: string; drawer?: MenuDrawer
}

/** The looks a profile may choose from on a device. required: an administrator requires the one in force. */
export type ExperienceChoice = {
  current: string; options: Option[]; url: string; chosen?: string
  required?: { value: string; by?: string; at?: string; scope: string }
}

/** The main menu, for one profile on one device. */
export type Menu = {
  version: number; formFactor: string; items: MenuEntry[]
  personal?: PersonalInfo; shell?: Shell; experiences?: ExperienceChoice; etag?: string
}
