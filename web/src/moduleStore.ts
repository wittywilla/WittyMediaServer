// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { api } from './api'
import { t, tk, tx } from './i18n'
import type { IntegrationSummary, NeedsOverride, OverrideRecord, Pending, UiSummary } from './pages/settings/store/overrides'

// What the server says about modules, for the three places that show them: the
// store in Settings, Add Library and first-run setup. Nothing here goes online.

export type Withdrawn = { version: string; severity: string; reason: string }
export type Offer = { version: string; minServer: string; maxServer: string; notes?: string; url?: string; published?: number; prerelease: boolean; size?: number; reason?: string; blocked?: string }
// The version installed was made for an older server, so it's turned off, its data kept: the server's
// words for it, and the one action (update, or check again). AskAdmin is for anyone who isn't an admin.
export type NeedsUpdate = { kind: 'needs-update' | 'not-ready'; version: string; update?: string; title: string; message: string; action: 'update' | 'check'; button: string; askAdmin: string }
export type ModuleEvent = { at: number; kind: string; version?: string; detail?: string }
export type ModuleSource = { repo: string; fingerprint: string; addedAt: number; addedBy?: string; store?: string }
export type ModuleStatus = {
  id: string; name: string; unavailable?: string; comesInside?: boolean; version: string; builtinVersion: string; delivery: string; updatable: boolean; license?: string
  minServer: string; maxServer: string; api: number; repo: string; stockRepo: string; state: 'builtin' | 'installed' | 'fallback'
  notice?: string; previous?: string; canRollback: boolean; latest?: Offer; tooNew?: Offer
  phase: 'idle' | 'downloading' | 'verifying' | 'installing' | 'failed' | 'needs-override'; done?: number; total?: number; error?: string
  group?: string; summary?: string; needs?: string[]; updates?: string; stays?: string; pin?: string
  withdrawn?: Withdrawn; lastFailure?: string; events?: ModuleEvent[]
  installed: boolean; core?: boolean; libraries?: string[]; requires?: string[]; requiredBy?: string[]
  source?: ModuleSource; noFork?: string; autoUpdate: boolean
  // Made for an older server, so turned off (needsUpdate); taken out of use for failing (blocked).
  needsUpdate?: NeedsUpdate; blocked?: { version: string; why: string }
  description?: string; publisher?: { name: string; url?: string }; icon?: string; enabled?: boolean
  // Installed past a rule (an override), its release status, what its SDUI and its integration.json
  // add, and a release held until someone accepts what it needs.
  override?: OverrideRecord; releaseStatus?: string; statusNote?: string; uiAdds?: UiSummary; integrationAdds?: IntegrationSummary; pending?: Pending
}
export type LibraryKind = { type: string; available: boolean; modules: ModuleRef[]; label?: string; shared?: boolean }
export type ModuleRef = { id: string; name: string; installed: boolean }
export type ModuleReport = { server: string; api: number; minApi: number; checkedAt?: number; checkError?: string; holdUntil?: number; modules: ModuleStatus[]; libraries: LibraryKind[]; sandbox?: { level: 'full' | 'partial' | 'limited' | 'unconfined'; title?: string; words?: string } }
export type VersionInfo = Offer & { builtin?: boolean; inUse?: boolean; installed?: boolean; older?: boolean; allowed: boolean; refused?: string; warning?: string; withdrawn?: Withdrawn; override?: NeedsOverride }
export type VersionList = { id: string; name: string; repo: string; inUse: string; pin?: string; checkedAt?: number; versions: VersionInfo[] }

// The store's shelves, in order. Core modules sit apart from these.
const GROUPS: [string, string][] = [['watch', tk('Watch')], ['discs', tk('Discs')], ['listen', tk('Listen')], ['read', tk('Read')], ['photos', tk('Photos')], ['tv', tk('Live TV')], ['games', tk('Games')], ['system', tk('System')]]

// shelves sorts modules by what they do. One whose group this build has no name
// for still shows, on a shelf of its own at the end.
export function shelves(mods: ModuleStatus[]): { id: string; title: string; modules: ModuleStatus[] }[] {
  const rest = mods.filter((m) => !GROUPS.some(([id]) => id === m.group))
  // On a shelf, the module that brings the most kinds of library comes first.
  const bySize = (a: ModuleStatus, b: ModuleStatus) => (b.libraries?.length || 0) - (a.libraries?.length || 0)
  return [
    ...GROUPS.map(([id, title]) => ({ id, title: tx(title), modules: mods.filter((m) => m.group === id).sort(bySize) })),
    { id: 'other', title: t('Other'), modules: rest },
  ].filter((s) => s.modules.length > 0)
}

// libraryKinds asks what kinds of library can be made. A build without modules, or
// an answer that doesn't come, gives nothing, which means everything is available:
// the server still has the last word when a library is made.
export const libraryKinds = () => api.get<{ libraries: LibraryKind[] }>('/modules/libraries').then((r) => r.libraries || []).catch(() => [] as LibraryKind[])

// What this server calls a kind of library, if it has chosen a name of its own.
export const kindTitle = (kinds: LibraryKind[] | null, type: string, usual: string) => kinds?.find((k) => k.type === type)?.label || usual

export const orList = (names: string[]) => names.length < 2 ? names[0] || '' : t('{list} or {last}', { list: names.slice(0, -1).join(', '), last: names[names.length - 1] })

// The kind's entry if its module is missing; undefined if it can be made.
export const missingKind = (kinds: LibraryKind[], type: string) => kinds.find((k) => k.type === type && !k.available)
