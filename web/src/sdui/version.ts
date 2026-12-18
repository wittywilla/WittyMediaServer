// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// This app draws one version of SDUI, the one its types were generated for. A document or a menu of any other
// version isn't drawn: the app says which side has to be updated (render/UpdateScreen.tsx).

import { SDUI_VERSION } from './screens.ts'

export type Older = 'app' | 'server'

// olderSide: which side is behind for what a server sent; null when both have the same version. Something without
// a version, or with one this app can't read, is from a server of before versions meant this.
export function olderSide(sent: unknown): Older | null {
  const version = (sent as { version?: unknown } | null)?.version
  if (version === SDUI_VERSION) return null
  return typeof version === 'number' && version > SDUI_VERSION ? 'app' : 'server'
}

export class VersionError extends Error {
  readonly older: Older
  constructor(older: Older) { super(`SDUI ${SDUI_VERSION}: the ${older} is older`); this.older = older; this.name = 'VersionError' }
}

export function checkVersion(sent: unknown): void {
  const older = olderSide(sent)
  if (older) throw new VersionError(older)
}
