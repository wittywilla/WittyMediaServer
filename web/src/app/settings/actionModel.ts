// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Which of the modules' actions belong on one title's or library's page. Nothing is drawn here.

import type { ModuleAction } from '../api/client.generated'

export type Subject = { on: 'item' | 'library'; id: string; mediaKind?: string; moduleKind?: string; libraryKind?: string }

// An empty list is for any kind. One that names kinds is for those alone: a kind that isn't known is none of them.
const takes = (kinds: string[], ...kind: (string | undefined)[]) => !kinds.length || kind.some((k) => !!k && kinds.includes(k))

export const actionsFor = (actions: ModuleAction[], about: Subject, role: string): ModuleAction[] =>
  actions.filter((a) => a.on === about.on && (role === 'admin' || a.admin === false)
    && takes(a.mediaKinds, about.mediaKind, about.moduleKind) && takes(a.libraryKinds, about.libraryKind))

/** Whether an action is for a kind that isn't the title's own: it may be the word its module has for it (moduleKind),
 * which a title's page doesn't say. */
export const wantsModuleKind = (actions: ModuleAction[], about: Subject) =>
  about.on === 'item' && actions.some((a) => a.on === 'item' && !takes(a.mediaKinds, about.mediaKind))
