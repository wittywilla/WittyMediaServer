// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Where a title can be watched (WEB-652): the best copy here, and, where the owner turned listings on, the services that
// offer it in a country. Read-only: nothing plays from them. The page is whole without this.

import { useEffect, useState } from 'react'
import { Link } from 'react-router-dom'
import { language, t } from '../../i18n'
import { Field, Select } from '../../ui/Field'
import { getWatchOffers, type WatchOffers } from '../api/client.generated'
import { useMe, useSession } from '../session'
import { Note } from './Note'
import { REGIONS, regionName } from './regions.ts'

const kindName = (kind: string) => {
  switch (kind) {
    case 'subscription': return t('With a subscription')
    case 'free': return t('Free')
    case 'ads': return t('Free with adverts')
    case 'rent': return t('To rent')
    case 'buy': return t('To buy')
    default: return kind
  }
}

export function WhereToWatch({ itemId }: { itemId: string }) {
  const { http } = useSession()
  const me = useMe()
  const [region, setRegion] = useState('')
  const [offers, setOffers] = useState<WatchOffers | null>(null)
  useEffect(() => {
    let live = true
    getWatchOffers(http, itemId, region ? { region } : {}).then((o) => { if (live) setOffers(o) }, () => { if (live) setOffers(null) })
    return () => { live = false }
  }, [http, itemId, region])
  if (!offers) return null
  const admin = me.role === 'admin'
  const groups = offers.groups.filter((g) => g.services.length)
  // Listings off, no key and no match are the owner's to mend; anyone else is shown nothing about services.
  const mend = offers.reason === 'noKey' || offers.reason === 'notMatched'
  const asked = offers.reason === undefined || offers.reason === 'unavailable'
  if (!asked && !(admin && mend) && !offers.here?.quality) return null
  const where = regionName(offers.region, language())
  return (
    <section className="te-section" aria-label={t('Where to watch')}>
      <h3>{t('Where to watch')}</h3>
      {offers.here?.quality && <p>{t('In your library')}: <span className="set-pill">{offers.here.quality}</span></p>}
      {asked && (
        <Field label={t('Country')}>
          <Select value={offers.region} onChange={(e) => setRegion(e.target.value)} options={[...new Set([offers.region, ...REGIONS])].map((r) => ({ value: r, label: regionName(r, language()) }))} />
        </Field>
      )}
      <div role="status">
        {asked && groups.map((g) => <p key={g.kind}><b>{kindName(g.kind)}</b>: <bdi>{g.services.map((s) => s.name).join(', ')}</bdi></p>)}
        {offers.reason === undefined && groups.length === 0 && <p className="muted">{t('No streaming service, rental or shop is listed for this in {region}.', { region: where })}</p>}
        {offers.reason === 'unavailable' && <p className="muted">{t('Where else this can be watched couldn’t be checked just now. It will be tried again later.')}</p>}
      </div>
      {admin && offers.reason === 'noKey' && <p className="muted">{t('To also see which services offer this, add a TMDB key in Settings. Only administrators see this note.')}</p>}
      {admin && offers.reason === 'notMatched' && <p className="muted">{t('This isn’t matched with a title, so the services that have it can’t be looked up. Only administrators see this note.')} <Link to="/settings/matches">{t('Fix matches')}</Link></p>}
      {asked && <>
        <p className="muted">
          {t('Nothing plays from these services.')}{' '}
          {offers.link && <a href={offers.link} target="_blank" rel="noopener noreferrer">{t('See the offers')}<span className="sr-only"> {t('(opens in a new tab)')}</span></a>}{' '}
          {offers.credit}
        </p>
        <Note kind="listings" />
      </>}
    </section>
  )
}
