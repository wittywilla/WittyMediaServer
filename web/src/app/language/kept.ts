// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Where the region choices are kept: with the person's account (/me/ui, "region"), and on this device so that the first
// drawing and the pages before sign-in already follow them. Someone (or a device) with no choice of their own gets the
// house's usual one, which an administrator sets on the server.
import { MATCH, readChoice, setRegionChoice, type RegionChoice } from '../../i18n/formats'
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
const forgetHere = () => { try { localStorage.removeItem(KEY) } catch { /* storage off */ } }

// The person's or device's own choice, and the house's for when there is none.
let own: RegionChoice | null = null
let house: RegionChoice = MATCH
const apply = () => setRegionChoice(own ?? house)

export function startRegion() {
  own = onDevice()?.choice ?? null
  apply()
}

/** What the server says the house usually writes; left out, each device as it is set up. */
export function setHouseRegion(choice: unknown) {
  const next = choice === undefined ? MATCH : readChoice(choice)
  if (JSON.stringify(next) === JSON.stringify(house)) return
  house = next
  if (!own) apply()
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
  own = theirs ?? mine
  apply()
  if (own) keepHere({ owner: me, choice: own })
  else forgetHere()
  loaded = me
  if (!theirs && mine) await toAccount(http, mine)
}

/** A choice just made. Without `http` nobody is signed in, and the device keeps it until someone is. */
export async function chooseRegion(choice: RegionChoice, me?: { http: Http; id: string }) {
  const before = own
  own = choice
  setRegionChoice(choice)
  keepHere({ owner: me?.id ?? '', choice })
  if (!me) return
  try { await toAccount(me.http, choice) } catch (e) {
    own = before
    apply()
    if (before) keepHere({ owner: me.id, choice: before })
    else forgetHere()
    throw e
  }
}
