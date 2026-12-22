// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// At the end of a title's page: how one show's episodes are listed, where a title can be watched, and its small print
// (the disc it comes off, a show's network, who its details are from; for administrators its file).

import { useEffect, useState } from 'react'
import { Link } from 'react-router-dom'
import { t } from '../../i18n'
import { bump } from '../../sdui/client'
import { onEpisodeViewChosen } from '../../sdui/extras/episodeView'
import { Button } from '../../ui/Button'
import { toast } from '../../ui/Toast'
import { getShowEpisodeLayout, getWatchOffers, resetShowEpisodeLayout, setShowEpisodeLayout, type Item, type ShowEpisodeLayout, type WatchKind, type WatchOffers } from '../api/client.generated'
import { useMe, useSession } from '../session'
import { why } from '../words'
import Credit from './Credit'
import { plainId, webAddress } from './title'
import './screens.css'

const kindWords = (kind: WatchKind): string => {
  switch (kind) {
    case 'subscription': return t('With a subscription')
    case 'free': return t('Free')
    case 'ads': return t('Free with adverts')
    case 'rent': return t('To rent')
    case 'buy': return t('To buy')
    default: return t('Elsewhere')
  }
}

/** `item` is the title (not set for a show, which isn't a title of its own to getItem everywhere); `id` its number. */
export default function TitleFacts({ kind, id, item, libraryId }: { kind: string; id: string; item: Item | null; libraryId: string }) {
  const { http } = useSession()
  const me = useMe()
  const admin = me?.role === 'admin'
  const show = kind === 'show'
  const [offers, setOffers] = useState<WatchOffers | null>(null)
  const [layout, setLayout] = useState<ShowEpisodeLayout | null>(null)
  useEffect(() => {
    setOffers(null); setLayout(null)
    let on = true
    if (['movie', 'disc', 'video', 'show'].includes(kind)) getWatchOffers(http, id).then((o) => { if (on) setOffers(o) }, () => {})
    // A show's layout is an administrators' route: nobody else asks.
    if (admin && show) getShowEpisodeLayout(http, id).then((l) => { if (on) setLayout(l) }, () => {})
    return () => { on = false }
  }, [http, id, kind, admin, show])

  // An administrator's Cards or Playlist is also this show's own, for everyone.
  useEffect(() => {
    if (!admin || !show) return
    return onEpisodeViewChosen((chosen, way) => {
      if (plainId(chosen) !== id) return
      setShowEpisodeLayout(http, id, { layout: way }).then(() => setLayout((was) => was && { ...was, own: way }), (e) => toast(why(e), { tone: 'danger' }))
    })
  }, [http, id, admin, show])

  const useDefault = async () => {
    try {
      await resetShowEpisodeLayout(http, id)
      setLayout((was) => was && { serverDefault: was.serverDefault })
      bump()
    } catch (e) { toast(why(e), { tone: 'danger' }) }
  }

  const link = webAddress(offers?.link)
  const network = item?.network ?? ''
  // Only administrators are told where the file is.
  const file = admin ? item?.path ?? '' : ''
  const disc = item?.source === 'disc-image' ? t('Disc image') : item?.source === 'disc-folder' ? t('Disc folder') : ''
  return (
    <div className="screen-facts">
      {layout?.own && <p><Button size="sm" variant="ghost" title={t('Use the layout set in Settings')} onClick={() => void useDefault()}>{t('Use the default layout')}</Button></p>}
      {!!offers?.groups.length && (
        <section aria-label={t('Where to watch')}>
          <h2>{t('Where to watch')}</h2>
          <dl>
            {offers.groups.map((g) => <div key={g.kind}><dt>{kindWords(g.kind)}</dt><dd>{g.services.map((s) => <span key={s.key} className="pill"><bdi>{s.name}</bdi></span>)}</dd></div>)}
          </dl>
          {link && <p><a href={link} target="_blank" rel="noopener noreferrer">{t('See all offers')}</a></p>}
          {offers.credit && <p className="muted">{offers.credit}</p>}
        </section>
      )}
      {(disc || network || file) && (
        <dl>
          {disc && <div><dt>{t('Source')}</dt><dd>{disc}</dd></div>}
          {network && <div><dt>{t('Network')}</dt><dd><Link to={'/brand/network/' + encodeURIComponent(network) + (libraryId ? '?library=' + encodeURIComponent(libraryId) : '')}><bdi>{network}</bdi></Link></dd></div>}
          {file && <div><dt>{t('File')}</dt><dd><bdi dir="ltr">{file}</bdi></dd></div>}
        </dl>
      )}
      {item?.describedBy && <Credit item={item} />}
    </div>
  )
}
