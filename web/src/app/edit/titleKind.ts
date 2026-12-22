// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// The film or series choice (PUT /meta/{target}/{id}/kind, operation setTitleKind). The one switch: while it is
// undefined the title editor shows no choice. Once client.generated.ts has setTitleKind, import it here and replace
// the last line with:
//   export const setKind: SetKind | undefined = (http, target, id, kind) => setTitleKind(http, target, id, { kind })

import type { Http } from '../api/http'

/** The target and kind the title has now, and its id where the answer says it. */
export type SetKind = (http: Http, target: string, id: string, kind: 'movie' | 'show') => Promise<{ target: string; kind: string; id?: string }>

export const setKind: SetKind | undefined = undefined
