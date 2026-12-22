// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// The film or series choice (PUT /meta/{target}/{id}/kind): administrators only; the server keeps the kind against
// scans and modules. The page goes on with the answer's target and kind.

import { setTitleKind } from '../api/client.generated'
import type { Http } from '../api/http'

/** The target and kind the title has now, and its id where the answer says it. */
export type SetKind = (http: Http, target: string, id: string, kind: 'movie' | 'show') => Promise<{ target: string; kind: string; id?: string }>

export const setKind: SetKind | undefined = (http, target, id, kind) => setTitleKind(http, target, id, { kind })
