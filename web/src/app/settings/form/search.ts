// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { fieldsOf, type SectionSpec } from './model.ts'

/** One thing a settings search can find: its words, the page it is on, and the element to go to (#id). */
export type SearchEntry = { page: string; id: string; title: () => string; desc?: () => string }

export const entries = (page: string, sections: SectionSpec[]): SearchEntry[] =>
  fieldsOf(sections).map((f) => ({ page, id: f.id, title: f.title, desc: f.desc }))
