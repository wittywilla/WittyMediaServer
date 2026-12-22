// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Where a disc module's routes are, and what to say when opening a disc fails. Module routes mount at
// /api/v2/modules/{id}/ (RUST-SERVER.md, RS5); the Http interface puts /api/v2 in front itself.

/** A module's id as the server names it: lower-case letters, digits and dashes. */
const MODULE_ID = /^[a-z0-9][a-z0-9-]{0,63}$/

/** The route prefix of a disc module, or null when `module` can't be a module's id. */
export function moduleBase(module: string): string | null {
  return MODULE_ID.test(module) ? `/modules/${module}` : null
}

/** How long opening a disc may take before the player says the module didn't answer. A slow drive or a big image on a
 * small machine takes a while; much longer means nothing is coming. */
export const OPEN_WAIT_MS = 60_000

export type OpenFailure = 'unreachable' | 'timeout' | 'said'

/** Why opening a disc failed: the module isn't there (not installed, not running, or the server doesn't mount modules
 * yet), it didn't answer in time, or it answered with its own reason, which the player shows as it is. */
export function openFailure(e: unknown): OpenFailure {
  if (e && typeof e === 'object') {
    const name = (e as { name?: string }).name
    if (name === 'TimeoutError' || name === 'AbortError') return 'timeout'
    const status = (e as { status?: number }).status
    const code = (e as { code?: string }).code ?? ''
    if (code === 'unreachable' || status === 0) return 'unreachable'
    // A disc module's own refusals carry its DISC codes, and the server's "too much at once" says what to do itself;
    // anything else at these statuses is the module missing.
    if ((status === 404 || status === 502 || status === 503) && !code.startsWith('DISC') && code !== 'WM3005') return 'unreachable'
  }
  return 'said'
}

/** What stands in the way, for the page that says it and what to do next. */
export type Failure = 'protected' | 'gone' | 'ended' | 'denied' | 'time' | 'unreachable' | 'timeout' | 'other'

/** `opening` is the disc being opened: only then does "not there" mean the disc itself. */
export function failureOf(e: unknown, opening: boolean): Failure {
  const code = (e as { code?: string } | null)?.code ?? ''
  const status = (e as { status?: number } | null)?.status
  if (code === 'screen_time') return 'time'
  if (code === 'DISC403') return 'protected'
  if (code === 'DISC410') return 'ended'
  if (opening && code === 'DISC404') return 'gone'
  if (status === 401 || status === 403) return 'denied'
  const why = openFailure(e)
  return why === 'said' ? 'other' : why
}
