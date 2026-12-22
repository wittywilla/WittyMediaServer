// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Under a title's header: the way up (its library, its show and season) and its genres, each a link.

import { useContext, useEffect, useState } from 'react'
import { Link } from 'react-router-dom'
import { t } from '../../i18n'
import type { NodeOf } from '../../sdui/screens'
import { getItem, type Item } from '../api/client.generated'
import { useSession } from '../session'
import { AppLibraries } from './libraries'
import './screens.css'

type Way = { item: Item; above: Item[] }

export default function DetailExtras({ place, header }: { place: 'tools' | 'below'; header: NodeOf<'DetailHeader'> }) {
  const { http } = useSession()
  const { list } = useContext(AppLibraries)
  const id = place === 'below' && /^\d+$/.test(header.props?.itemId ?? '') ? header.props!.itemId! : ''
  const [way, setWay] = useState<Way | null>(null)
  useEffect(() => {
    setWay(null)
    if (!id) return
    let on = true
    void (async () => {
      const item = await getItem(http, id)
      const above: Item[] = []
      // An episode's season, then its show.
      for (let at = item.parentId; at && above.length < 2; at = above[0].parentId) above.unshift(await getItem(http, at))
      if (on) setWay({ item, above })
    })().catch(() => {})
    return () => { on = false }
  }, [http, id])
  if (!way || way.item.id !== id) return null
  const { item, above } = way
  const library = list?.find((l) => l.id === item.libraryId)
  const show = above.find((a) => a.kind === 'show')
  const season = above.find((a) => a.kind === 'season')
  const up = (i: Item) => (i.kind === 'show' ? '/show/' + encodeURIComponent(i.id) : '/item/' + encodeURIComponent(i.id))
  return (
    <div className="screen-way">
      {(library || above.length > 0) && (
        <nav aria-label={t('Where this is')}>
          {library && <Link to={'/library/' + encodeURIComponent(library.id)}><bdi>{library.name}</bdi></Link>}
          {show && <Link to={up(show)}><bdi>{show.title}</bdi></Link>}
          {season && <Link to={show ? up(show) + '?season=' + (season.index ?? 0) : up(season)}>{season.index === 0 ? t('Specials') : t('Season {number}', { number: season.index ?? 0 })}</Link>}
          {item.kind === 'episode' && item.index !== undefined && <span>{t('Episode {number}', { number: item.index })}</span>}
        </nav>
      )}
      {!!item.genres?.length && library && (
        <nav aria-label={t('Genres')}>
          {item.genres.slice(0, 4).map((g) => <Link key={g} to={'/library/' + encodeURIComponent(library.id) + '?genre=' + encodeURIComponent(g)}><bdi>{g}</bdi></Link>)}
        </nav>
      )}
    </div>
  )
}
