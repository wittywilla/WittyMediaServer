// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The disc player: a DVD or Blu-ray with its real menus, played through a disc module's routes
// (contract/disc-playback.openapi.json). Mount it as <DiscPlayer http base item />.
export { default as DiscPlayer } from './DiscPlayer'
export type { DiscMemory, DiscPlayerProps } from './DiscPlayer'
export { DEFAULT_PREFS, isLocked, withDefaults, type DiscPrefs } from './prefs'
export { discKey, discPrefsOf, discQuery, viewChangeOf, type DiscQuery } from './view'
export type { Start } from './types'
