// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The titles of a party's queue, asked for one by one and kept while the page is.
import { useEffect, useState } from 'react'
import { getItem } from '../api/client.generated'
import { useSession } from '../session'

export function useTitles(ids: readonly string[]): Record<string, string> {
  const { http } = useSession()
  const [titles, setTitles] = useState<Record<string, string>>({})
  const key = ids.join(',')
  useEffect(() => {
    let on = true
    void (async () => {
      for (const id of new Set(ids)) {
        if (!on) return
        if (!id || titles[id] !== undefined) continue
        await getItem(http, id).then((i) => { if (on) setTitles((was) => ({ ...was, [id]: i.title })) }, () => {})
      }
    })()
    return () => { on = false }
  }, [http, key]) // eslint-disable-line react-hooks/exhaustive-deps
  return titles
}
