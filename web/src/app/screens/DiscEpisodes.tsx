// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A series disc's page: which of its episodes this account has seen, and going on with the next. The server keeps them
// (getDiscTitles); before any has been played there are none, and nothing is shown.

import { useCallback, useEffect, useState } from 'react'
import { Link } from 'react-router-dom'
import { t } from '../../i18n'
import { getDiscTitles, type DiscTitles } from '../api/client.generated'
import { useChanges } from '../events'
import { clock, playedElsewhere } from '../player/media'
import { useSession } from '../session'
import { episodeRoute, nextEpisode } from './title'
import './screens.css'

export default function DiscEpisodes({ item }: { item: string }) {
  const { http } = useSession()
  const [kept, setKept] = useState<{ item: string; found: DiscTitles } | null>(null)
  const read = useCallback(() => {
    // A disc that keeps none, or a title no module plays, shows nothing.
    getDiscTitles(http, item).then((found) => setKept({ item, found }), () => setKept(null))
  }, [http, item])
  useEffect(read, [read])
  useChanges(['progress'], read)
  const found = kept?.item === item ? kept.found : null
  const route = found?.route ? playedElsewhere({ url: '', route: found.route }) : null
  if (!found?.titles.length || !route) return null
  const next = nextEpisode(found.titles)
  return (
    <section className="screen-episodes" aria-labelledby="disc-episodes">
      <h2 id="disc-episodes">{t('Episodes you have watched')}</h2>
      {next && <Link className="screen-episodes-next" to={episodeRoute(route, next.title, next.positionMs)}>{t('Go on with episode {number}', { number: next.episode })}</Link>}
      <ul>
        {found.titles.map((e) => (
          <li key={e.title}>
            <Link to={episodeRoute(route, e.title, e.positionMs)}>{t('Episode {number}', { number: e.episode })}</Link>
            <span>{e.watched ? t('Watched') : e.positionMs > 0 ? t('Stopped at {time}', { time: clock(e.positionMs / 1000) }) : t('Not watched')}</span>
          </li>
        ))}
      </ul>
    </section>
  )
}
