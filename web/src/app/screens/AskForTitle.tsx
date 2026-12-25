// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// On the search page of a child who may: "ask a parent" for what was searched for, and what became of earlier asks.
import { useState } from 'react'
import { Link } from 'react-router-dom'
import { date, t } from '../../i18n'
import { toast } from '../../ui/Toast'
import { getMyLimits, getMyTitleRequests, requestTitle, type TitleRequest } from '../api/client.generated'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { useSession } from '../session'
import { why } from '../words'

export default function AskForTitle({ q }: { q: string }) {
  const { http } = useSession()
  const limits = useReload(() => getMyLimits(http))
  if (!limits.value?.mayAskForTitles) return null
  return <Asks q={q.trim()} />
}

function Asks({ q }: { q: string }) {
  const { http } = useSession()
  const mine = useReload(() => getMyTitleRequests(http))
  // A parent's answer comes as a notification.
  useChanges(['notifications'], mine.reload)
  const [sending, setSending] = useState(false)
  const asked = mine.value?.requests ?? []
  const waiting = asked.some((r) => r.state === 'waiting' && r.words.toLowerCase() === q.toLowerCase())
  const ask = () => {
    setSending(true)
    requestTitle(http, { words: q }).then(() => mine.reload(), (e: unknown) => toast(why(e), { tone: 'danger' })).finally(() => setSending(false))
  }
  const state = (r: TitleRequest) => r.state === 'waiting' ? t('Asked. You’ll see it here when they answer.')
    : r.state === 'yes' ? (r.until ? t('Yes. You can watch it until {when}.', { when: date(r.until, { weekday: 'short', hour: 'numeric', minute: '2-digit' }) }) : t('Yes'))
      : r.state === 'no' ? t('The answer was no.') : t('No longer open')
  return (
    <section className="search-ask" aria-label={t('Ask a parent')}>
      {q && !waiting && <p><button type="button" className="btn sm" disabled={sending} aria-busy={sending} onClick={ask}>{t('Ask a parent for “{words}”', { words: q })}</button></p>}
      {asked.length > 0 && (
        <ul aria-label={t('What you asked for')}>
          {asked.slice(0, 5).map((r) => (
            <li key={r.id}><b dir="auto">{r.words}</b> <span role="status">{state(r)}</span>
              {r.state === 'yes' && r.itemId && <Link className="btn sm primary" to={'/item/' + r.itemId} aria-label={t('Open') + ': ' + r.words}>{t('Open')}</Link>}
            </li>
          ))}
        </ul>
      )}
    </section>
  )
}
