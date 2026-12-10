// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { api } from './api'
import { registrationOf } from './moduleRegistry'

// Shared features in the web app (module API 7, WittyModule docs/EXTENSION-POINTS.md): a module's
// bundle offers a feature to other bundles by returning it from register(host) under `features`,
// with its name; another bundle asks for it with host.features.get(name). The server says which
// module offers which feature to this person (GET /api/extensions, `features`): its registry has
// already left out a module whose required features aren't there, and one a profile is kept from,
// so a bundle never reaches another's insides and gets only what the registry allows.

export type WebFeature = { name: string; version: string; module: string }
export type FeatureFound = { name: string; version: string; module: string; value: unknown }

let asking: Promise<WebFeature[]> | null = null

/** The web features this person's modules offer, asked once per page load. */
export function webFeatures(): Promise<WebFeature[]> {
  if (!asking) {
    asking = api.get<{ features?: WebFeature[] }>('/extensions')
      .then((r) => r.features || [])
      .catch(() => { asking = null; return [] })
  }
  return asking
}

/** Asks the server again: after a module is added, removed, turned on or off. */
export function refreshWebFeatures() { asking = null }

/** A shared feature a bundle offers, or null when no module in use offers it to this person. */
export async function featureFor(name: string): Promise<FeatureFound | null> {
  const f = (await webFeatures()).find((x) => x.name === name)
  if (!f) return null
  const reg = await registrationOf(f.module)
  const value = (reg?.features as Record<string, unknown> | undefined)?.[name]
  return value === undefined ? null : { ...f, value }
}
