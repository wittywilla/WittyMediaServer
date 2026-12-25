// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Where the region choices are kept: with the person's account (/me/ui, "region"), and on this device so that the first
// drawing and the pages before sign-in already follow them.
import { MATCH, readChoice, regionChoice, setRegionChoice, type RegionChoice } from '../../i18n/formats'
import { getMyUi, setMyUi } from '../api/client.generated'
import type { Http } from '../api/http'

const KEY = 'wms.region'
// Whose choice the device keeps: '' for one made before anyone signed in.
type Kept = { owner: string; choice: RegionChoice }

function onDevice(): Kept | null {
  try {
    const o = JSON.parse(localStorage.getItem(KEY) ?? 'null') as { owner?: unknown; choice?: unknown } | null
    return o ? { owner: typeof o.owner === 'string' ? o.owner : '', choice: readChoice(o.choice) } : null
  } catch { return null }
}
const keepHere = (kept: Kept) => { try { localStorage.setItem(KEY, JSON.stringify(kept)) } catch { /* storage off */ } }

export function startRegion() {
  const kept = onDevice()
  if (kept) setRegionChoice(kept.choice)
}

async function toAccount(http: Http, choice: RegionChoice) {
  const ui = await getMyUi(http)
  await setMyUi(http, { document: { ...ui.document, region: choice } })
}

let loaded = ''

/** After sign-in: the person's own choice; one made on this device before anyone signed in becomes theirs. */
export async function loadRegion(http: Http, me: string, signal?: AbortSignal) {
  if (loaded === me) return
  const ui = await getMyUi(http, { signal })
  const kept = onDevice()
  const theirs = ui.document.region !== undefined ? readChoice(ui.document.region) : null
  const mine = kept && (kept.owner === '' || kept.owner === me) ? kept.choice : null
  const choice = theirs ?? mine ?? MATCH
  setRegionChoice(choice)
  keepHere({ owner: me, choice })
  loaded = me
  if (!theirs && mine && !mine.match) await toAccount(http, mine)
}

/** A choice just made. Without `http` nobody is signed in, and the device keeps it until someone is. */
export async function chooseRegion(choice: RegionChoice, me?: { http: Http; id: string }) {
  const before = regionChoice()
  setRegionChoice(choice)
  keepHere({ owner: me?.id ?? '', choice })
  if (!me) return
  try { await toAccount(me.http, choice) } catch (e) {
    setRegionChoice(before)
    keepHere({ owner: me.id, choice: before })
    throw e
  }
}
