// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Where an administrator had come to in first-time setup, kept in this browser once there is an account, so loading the
// page again carries on from there. Nothing is kept when setup isn't under way.

const KEY = 'wms.setupStep'
export const LATER = ['libraries', 'people', 'music', 'network', 'ready'] as const
export type Later = (typeof LATER)[number]

export function setupLeft(): Later | null {
  try { const kept = localStorage.getItem(KEY); return LATER.find((s) => s === kept) ?? null } catch { return null }
}
export function keepStep(step: Later | null) {
  try { if (step) localStorage.setItem(KEY, step); else localStorage.removeItem(KEY) } catch { /* only until the page is loaded again */ }
}
