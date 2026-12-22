// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Whether the song playing is liked. null until it is known, and then there is a button to show.
import { useEffect, useState } from 'react'
import { toast } from '../../ui/Toast'
import { getItem, setReaction } from '../api/client.generated'
import type { Http } from '../api/http'
import { useChanges } from '../events'
import { why } from '../words'

export function useLike(http: Http, songId: string | null) {
  const [told, setTold] = useState<{ id: string; liked: boolean } | null>(null)
  const [asks, setAsks] = useState(0)
  useEffect(() => {
    if (!songId) return
    let on = true
    getItem(http, songId).then((i) => { if (on) setTold({ id: songId, liked: i.reaction === 1 }) }, () => {})
    return () => { on = false }
  }, [http, songId, asks])
  useChanges(['me'], () => setAsks((n) => n + 1))
  const liked = songId && told?.id === songId ? told.liked : null
  const toggle = () => {
    if (!songId || liked === null) return
    setTold({ id: songId, liked: !liked })
    setReaction(http, songId, { value: liked ? 0 : 1 }).catch((e) => { setTold({ id: songId, liked }); toast(why(e), { tone: 'danger' }) })
  }
  return { liked, toggle }
}
