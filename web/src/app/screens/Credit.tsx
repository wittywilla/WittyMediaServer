// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Who a title's details are from, in the words each provider asks for. Shown to everyone.
import type { ReactNode } from 'react'
import { t } from '../../i18n'
import { linked } from '../../ui/linked'
import type { Item } from '../api/client.generated'
import { creditUrl } from './title'

const LICENCE = 'https://creativecommons.org/licenses/by-sa/4.0/'
const Out = ({ to, children }: { to: string; children: ReactNode }) => <a href={to} target="_blank" rel="noopener noreferrer">{children}</a>

export default function Credit({ item }: { item: Item }) {
  const by = item.describedBy!
  const url = creditUrl(item)
  const name = url ? <Out to={url}><bdi>{by.name}</bdi></Out> : <bdi>{by.name}</bdi>
  const licence = <Out to={LICENCE}>CC BY-SA 4.0</Out>
  switch (by.provider) {
    case 'tmdb': return <p className="muted">{linked(t('Details from {name}.'), { name })} {t('This product uses the TMDB API but is not endorsed or certified by TMDB.')}</p>
    case 'tvdb': return <p className="muted">{linked(t('Metadata provided by {name}.'), { name })} {t('Please consider adding missing information or subscribing.')}</p>
    case 'tvmaze': return <p className="muted">{linked(t('TV information from {name}, shared under {licence}.'), { name, licence })}</p>
    case 'anilist': return <p className="muted">{linked(t('Anime information from {name}.'), { name })}</p>
    case 'wikidata': return <p className="muted">{linked(t('Facts from {name}; plot summary from Wikipedia, shared under {licence}.'), { name, licence })}</p>
    default: return <p className="muted">{linked(t('Details from {name}.'), { name })}</p>
  }
}
