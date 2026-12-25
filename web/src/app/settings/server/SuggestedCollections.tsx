// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Collections the server suggests from what is here: a movie series, a director, a season. Nothing is made without a
// yes, and a suggestion turned down stays turned down. No media file is ever changed.
import { useRef, useState } from 'react'
import { t, tn } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { toast } from '../../../ui/Toast'
import { dismissCollectionProposal, getPicturePath, listCollectionProposals, makeProposedCollection, type CollectionProposal } from '../../api/client.generated'
import { BASE } from '../../api/http'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, PageHead, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import './server.css'

const from = (kind: CollectionProposal['kind']) => (kind === 'series' ? t('Movie series') : kind === 'director' ? t('Director') : t('Season'))

export function SuggestedCollections() {
  const { http } = useSession()
  const [busy, setBusy] = useState('')
  const found = useReload(() => listCollectionProposals(http))
  const list = useRef<HTMLDivElement>(null)
  useChanges(['items'], found.reload)
  const answer = async (p: CollectionProposal, yes: boolean) => {
    setBusy((yes ? 'y' : 'n') + p.key)
    try {
      await (yes ? makeProposedCollection(http, { key: p.key }) : dismissCollectionProposal(http, { key: p.key }))
      toast(yes ? t('{title} is made', { title: p.name }) : t('{title} won’t be suggested again', { title: p.name }))
      // The row goes away with its buttons: a remote or a keyboard stays on the list.
      list.current?.focus()
    } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(''); found.reload() }
  }

  const head = <PageHead title={t('Suggested collections')} desc={t('Made from the movies here. Nothing is made until you say so, and what you make is shared: each person sees only what their limits allow.')} />
  const view = found.value
  if (!view) return <>{head}{found.failed ? <LoadFailed what={t('Suggested collections')} why={why(found.failed)} retry={found.reload} /> : <Spinner />}</>
  return (
    <>
      {head}
      {found.failed != null && <p className="set-note bad" role="alert">{why(found.failed)}</p>}
      <Section id="suggested-collections" title={t('Suggestions')} desc={t('A movie series, a director with several movies here, or a season your tags name, such as christmas or halloween.')}>
        <div ref={list} tabIndex={-1}>
          {view.proposals.length === 0 ? <p className="srv-muted">{t('Nothing to suggest right now.')}</p> : (
            <ul className="srv-rows">
              {view.proposals.map((p) => (
                <li key={p.key} className="srv-row">
                  <div>
                    <b><bdi>{p.name}</bdi></b>
                    <span className="srv-muted">{[from(p.kind), tn('{count} movie', '{count} movies', p.count)].join(' · ')}</span>
                    <ul className="srv-posters" aria-hidden="true">
                      {p.movies.filter((m) => m.posterId).map((m) => <li key={m.id}><img src={BASE + getPicturePath(m.posterId!, { w: 128 })} alt="" loading="lazy" onError={(e) => { e.currentTarget.closest('li')!.hidden = true }} /></li>)}
                    </ul>
                    <span className="srv-muted">{p.movies.map((m) => m.title + (m.year ? ` (${m.year})` : '')).join(', ') + (p.count > p.movies.length ? ', …' : '')}</span>
                  </div>
                  <div className="srv-row-actions">
                    <Button size="sm" variant="primary" busy={busy === 'y' + p.key} onClick={() => void answer(p, true)} aria-label={t('{action}: {title}', { action: t('Make it'), title: p.name })}>{t('Make it')}</Button>
                    <Button size="sm" busy={busy === 'n' + p.key} onClick={() => void answer(p, false)} aria-label={t('{action}: {title}', { action: t('No thanks'), title: p.name })}>{t('No thanks')}</Button>
                  </div>
                </li>
              ))}
            </ul>
          )}
        </div>
      </Section>
    </>
  )
}
