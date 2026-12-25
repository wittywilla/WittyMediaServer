// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The event that opens the key help (ui/KeyHelp.tsx); a separate file so shortcuts.ts needn't load React.
export const HELP_EVENT = 'wms:keyhelp'

// A player in front that shows its own list says so, and the app's general one then stays away.
let takers = 0
export const takeHelp = () => { takers++; return () => { takers-- } }
export const helpTaken = () => takers > 0
