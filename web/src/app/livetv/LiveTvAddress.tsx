// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { Navigate } from 'react-router-dom'

/**
 * /tv/guide and /tv/recordings are names the server's address table gives to screens of an app's own. This app draws
 * neither: the guide and the recordings are on the server's Live TV page, so both addresses go there.
 */
export function LiveTvAddress() {
  return <Navigate replace to="/tv" />
}
