// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The libraries as the app's pages over the server's need them: null while they aren't known, which isn't the same as none.

import { createContext } from 'react'
import type { Library } from '../api/client.generated'

export const AppLibraries = createContext<{ list: Library[] | null; failed: boolean; reload: () => void }>({ list: null, failed: false, reload: () => {} })
