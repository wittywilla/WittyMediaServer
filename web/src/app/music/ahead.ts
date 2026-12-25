// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Songs to have ready to sing to: whether this person may choose them, and choosing them from any page.
import { useEffect, useState } from 'react'
import { t, tn } from '../../i18n'
import { toast } from '../../ui/Toast'
import { chooseKaraokeAhead, getKaraokeAhead } from '../api/client.generated'
import type { Http } from '../api/http'
import { why } from '../words'

export const AHEAD_PATH = '/music/karaoke'

// Asked once for a while, not on every page: the server still has the last word when songs are chosen.
const KEEP_MS = 5 * 60_000
let known: { http: Http; at: number; may: Promise<boolean> } | null = null

export function useMayPrepare(http: Http, on: boolean): boolean {
  const [may, setMay] = useState(false)
  useEffect(() => {
    if (!on) return
    let live = true
    if (!known || known.http !== http || Date.now() - known.at > KEEP_MS) {
      known = { http, at: Date.now(), may: getKaraokeAhead(http).then((a) => a.mayChoose, () => { known = null; return false }) }
    }
    void known.may.then((yes) => { if (live) setMay(yes) })
    return () => { live = false }
  }, [http, on])
  return on && may
}

/** Songs, albums or artists onto the list; `open` goes to it. */
export async function prepareAhead(http: Http, itemIds: string[], open: () => void) {
  try {
    const all = await chooseKaraokeAhead(http, { itemIds })
    toast(all.waiting ? tn('{count} song waits to be made ready for karaoke', '{count} songs wait to be made ready for karaoke', all.waiting) : t('Ready for karaoke'),
      { tone: 'ok', action: { label: t('Show the list'), run: open } })
  } catch (e) { toast(why(e), { tone: 'danger' }) }
}
