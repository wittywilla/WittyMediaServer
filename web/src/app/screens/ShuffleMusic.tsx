// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// "Shuffle my music", on the title row of a music library: a queue of songs drawn from all of it.
import { useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { toast } from '../../ui/Toast'
import { listMusicSongs, startQueue } from '../api/client.generated'
import { Shuffle } from '../music/Shuffle'
import { useSession } from '../session'
import { why } from '../words'

/** How many songs the queue gets, and how many of the library's are looked through for them. */
const QUEUED = 500, LOOKED = 5000, PAGE = 500

export function ShuffleMusic({ library }: { library: string }) {
  const { http } = useSession()
  const go = useNavigate()
  const [busy, setBusy] = useState(false)
  const play = async () => {
    setBusy(true)
    try {
      const ids: string[] = []
      let cursor: string | undefined
      do {
        const page = await listMusicSongs(http, { library, limit: PAGE, cursor })
        ids.push(...page.items.map((s) => s.id))
        cursor = page.nextCursor
      } while (cursor && ids.length < LOOKED)
      if (!ids.length) { toast(t('No songs here yet.')); return }
      for (let i = 0; i < Math.min(QUEUED, ids.length); i++) {
        const j = i + Math.floor(Math.random() * (ids.length - i));
        [ids[i], ids[j]] = [ids[j], ids[i]]
      }
      await startQueue(http, { items: ids.slice(0, QUEUED), start: 0 })
      go('/play/now')
    } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  return <Button size="sm" variant="primary" busy={busy} icon={<Shuffle />} onClick={() => void play()}>{t('Shuffle my music')}</Button>
}
