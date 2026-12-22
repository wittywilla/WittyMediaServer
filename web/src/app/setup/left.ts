// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Where an administrator had come to in first-time setup, kept in this browser once there is an account, so loading the
// page again carries on from there. Nothing is kept when setup isn't under way.

const KEY = 'wms.setupStep'
const ADVANCED = 'wms.setupAdvanced'

export function setupLeft(): string | null {
  try { return localStorage.getItem(KEY) } catch { return null }
}
export function keepStep(step: string | null) {
  try {
    if (step) localStorage.setItem(KEY, step)
    else { localStorage.removeItem(KEY); localStorage.removeItem(ADVANCED) }
  } catch { /* only until the page is loaded again */ }
}
export function leftAdvanced(): boolean {
  try { return localStorage.getItem(ADVANCED) === '1' } catch { return false }
}
export function keepAdvanced(on: boolean) {
  try { if (on) localStorage.setItem(ADVANCED, '1'); else localStorage.removeItem(ADVANCED) } catch { /* as above */ }
}
