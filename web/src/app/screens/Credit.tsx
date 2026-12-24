// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Who a title's details are from, in the words each provider asks for. Shown to everyone.
import type { ReactNode } from 'react'
import { t, tg, tk } from '../../i18n'
import type { Item } from '../api/client.generated'
import { creditUrl } from './title'

const LICENCE = 'https://creativecommons.org/licenses/by-sa/4.0/'
const Out = ({ to, children }: { to: string; children: ReactNode }) => <a href={to} target="_blank" rel="noopener noreferrer">{children}</a>

export default function Credit({ item }: { item: Item }) {
  const by = item.describedBy!
  const url = creditUrl(item)
  const name = url ? <Out to={url}><bdi>{by.name}</bdi></Out> : <bdi>{by.name}</bdi>
  const licence = <Out to={LICENCE}>CC BY-SA 4.0</Out>
  const [tv, tvUnder] = tg(tk('TV information from'), tk('shared under'))
  const [facts, plot] = tg(tk('Facts from'), tk('plot summary from Wikipedia, shared under'))
  switch (by.provider) {
    case 'tmdb': return <p className="muted">{t('Details from')} {name}. {t('This product uses the TMDB API but is not endorsed or certified by TMDB.')}</p>
    case 'tvdb': return <p className="muted">{t('Metadata provided by')} {name}. {t('Please consider adding missing information or subscribing.')}</p>
    case 'tvmaze': return <p className="muted">{tv} {name}, {tvUnder} {licence}.</p>
    case 'anilist': return <p className="muted">{t('Anime information from')} {name}.</p>
    case 'wikidata': return <p className="muted">{facts} {name}; {plot} {licence}.</p>
    default: return <p className="muted">{t('Details from')} {name}.</p>
  }
}
