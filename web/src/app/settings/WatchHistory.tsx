// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What an account watched and listened to, a page at a time, and forgetting it.
import { useEffect, useState } from 'react'
import { Link } from 'react-router-dom'
import { date, t } from '../../i18n'
import { Button } from '../../ui/Button'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import type { WatchHistory, WatchHistoryEntry } from '../api/client.generated'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { withPage } from './historyModel.ts'
import './watch-history.css'

const STEP = 10

type Props = {
  load: (cursor?: string) => Promise<WatchHistory>
  /** Left out where this person may not forget it. */
  forget?: () => Promise<void>
  /** The question before forgetting: its title and what goes. */
  question: string
  lost: string
}

export function WatchHistoryList({ load, forget, question, lost }: Props) {
  const [entries, setEntries] = useState<WatchHistoryEntry[] | null>(null)
  const [next, setNext] = useState<string>()
  const [failed, setFailed] = useState<unknown>(null)
  const [busy, setBusy] = useState(false)
  // Ten at first, and ten more each time: the list is the foot of a longer page.
  const [shown, setShown] = useState(STEP)
  const page = async (cursor?: string) => {
    setBusy(true); setFailed(null)
    try {
      const got = await load(cursor)
      setEntries((had) => (cursor && had ? withPage(had, got.entries) : got.entries))
      setNext(got.next)
    } catch (e) { setFailed(e) } finally { setBusy(false) }
  }
  const more = () => {
    if (next && entries && shown + STEP > entries.length) void page(next)
    setShown((n) => n + STEP)
  }
  // Once: whoever shows another account's gives this a key.
  useEffect(() => { void page() }, [])
  const clear = async () => {
    if (!forget || !await ask({ title: question, body: lost, confirm: t('Forget it'), danger: true })) return
    try { await forget(); await page(); toast(t('Forgotten')) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  if (!entries) return failed ? <LoadFailed what={t('Watch history')} why={why(failed)} retry={() => void page()} /> : <Spinner />
  return (
    <div className="app-pad">
      {entries.length ? (
        <ul className="wh-list">
          {entries.slice(0, shown).map((e) => (
            <li key={e.day + e.itemId}>
              <Link to={'/item/' + encodeURIComponent(e.itemId)}><bdi>{e.show ? `${e.show}: ${e.title}` : e.title}</bdi></Link>
              <span>{date(e.day + 'T12:00:00', { dateStyle: 'medium' })} · {e.seconds < 60 ? t('under 1 min') : t('{m} min', { m: Math.round(e.seconds / 60) })}</span>
            </li>
          ))}
        </ul>
      ) : <p className="muted" role="status">{t('Nothing watched.')}</p>}
      {!!failed && <p className="error" role="alert">{why(failed)}</p>}
      <div className="app-actions">
        {(shown < entries.length || next) && <Button size="sm" busy={busy} onClick={more}>{t('Show more')}</Button>}
        {forget && entries.length > 0 && <Button size="sm" variant="danger" onClick={() => void clear()}>{t('Clear history')}</Button>}
      </div>
    </div>
  )
}
