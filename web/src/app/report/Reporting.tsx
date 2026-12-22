// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect } from 'react'
import { useSession } from '../session'
import { startReporting } from './start'

/** Mounted once inside the session: reports errors while someone is signed in. */
export function Reporting() {
  const { http, me, server, held } = useSession()
  // Held back for two-step sign-in, nothing may be sent.
  const signedIn = !!me && !held
  useEffect(() => (signedIn ? startReporting(http, server.version) : undefined), [http, signedIn, server.version])
  return null
}
