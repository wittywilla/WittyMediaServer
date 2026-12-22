// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Whether the song playing is liked. null until it is known, and then there is a button to show.
import { useEffect, useState } from 'react'
import { toast } from '../../ui/Toast'
import { listLikedSongs, setReaction } from '../api/client.generated'
import type { Http } from '../api/http'
import { useChanges } from '../events'
import { why } from '../words'

export function useLike(http: Http, songId: string | null) {
  const [ids, setIds] = useState<Set<string> | null>(null)
  const [asks, setAsks] = useState(0)
  const wanted = !!songId
  useEffect(() => {
    if (!wanted) return
    listLikedSongs(http).then((l) => setIds(new Set(l.ids)), () => {})
  }, [http, wanted, asks])
  useChanges(['me'], () => setAsks((n) => n + 1))
  const liked = songId && ids ? ids.has(songId) : null
  const toggle = () => {
    if (!songId || liked === null) return
    const put = (on: boolean) => setIds((was) => { const to = new Set(was); if (on) to.add(songId); else to.delete(songId); return to })
    put(!liked)
    setReaction(http, songId, { value: liked ? 0 : 1 }).catch((e) => { put(liked); toast(why(e), { tone: 'danger' }) })
  }
  return { liked, toggle }
}
