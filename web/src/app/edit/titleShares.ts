// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The one place that knows how the links made for one title are asked for (WEB-650). The contract has no route for it
// yet (listShares has no title filter): when it does, set titleShares to the generated listTitleShares and the Share
// dialog lists them with a button to end each.

import type { ShareList } from '../api/client.generated'
import type { Http } from '../api/http'

export type TitleShares = (http: Http, itemId: string) => Promise<ShareList>

export const titleShares: TitleShares | undefined = undefined as TitleShares | undefined
