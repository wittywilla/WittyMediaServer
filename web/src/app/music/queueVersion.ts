// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A change to the play queue from a page, where the player's own copy of it isn't at hand. The server takes a change
// only with the version it was made from; when another device was first, it is made once more from the newer one.
import { getQueue } from '../api/client.generated'
import { Failed, type Http } from '../api/http'

export async function onQueue<T>(http: Http, change: (query: { version: number }) => Promise<T>): Promise<T> {
  const now = async () => ({ version: (await getQueue(http)).version })
  try { return await change(await now()) } catch (e) {
    if (!(e instanceof Failed) || e.status !== 412) throw e
    return change(await now())
  }
}
