// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The one place that knows about the plain-text settings file (WEB-468). The contract has no route for it yet: when it
// does, set readSettingsFile to the generated function and the notice in Network.tsx shows.

import type { Http } from '../../api/http'

export type SettingsFile = { path: string; skipped: string[] }

export const readSettingsFile: ((http: Http) => Promise<SettingsFile>) | undefined = undefined as ((http: Http) => Promise<SettingsFile>) | undefined
