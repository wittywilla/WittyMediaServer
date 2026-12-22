// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A film or show library to start with: what was being watched, a row for each category, and the ways in by studio,
// network, collection and service. Anything asked for (a filter, an order, All titles) is the server's grid instead,
// and so is a library too bare for rows. A row asks for its titles when it comes near the screen.

import { useEffect, useRef, useState, type ReactNode } from 'react'
import { Link } from 'react-router-dom'
import { num, t, tn } from '../../i18n'
import { LinkButton } from '../../ui/Button'
import { browseTitles, getBrowseShelves, getPicturePath, listContinueWatching, type BrowsePage, type Item } from '../api/client.generated'
import { BASE } from '../api/http'
import { useReload } from '../forms'
import { useSession } from '../session'
import { Spinner } from '../ui/parts'
import { useCardSet, wideCards } from './cardSet'
import './browse.css'

/** The kinds of library that start as shelves. */
export const SHELVED = ['movies', 'shows', 'anime', 'discs', 'videos']
const ROW = 20

export function LibraryShelves({ library, name, search, tools, children }: { library: string; name: string; search: string; tools?: ReactNode; children: (back?: ReactNode) => ReactNode }) {
  const { http } = useSession()
  const { value, failed } = useReload(() => getBrowseShelves(http, { library }))
  const here = '/library/' + encodeURIComponent(library)
  const bare = !!value && !value.categories.some((c) => !c.hidden) && !value.studios.length && !value.networks.length
  if (failed || bare) return <>{children()}</>
  if (search) return <>{children(<LinkButton size="sm" variant="ghost" to={here}>{t('Back to shelves')}</LinkButton>)}</>
  if (!value) return <Spinner />
  const categories = value.categories.filter((c) => !c.hidden).sort((a, b) => (a.position || Infinity) - (b.position || Infinity))
  const to = (key: string, v: string) => here + '?' + key + '=' + encodeURIComponent(v)
  const brand = (kind: 'studio' | 'network', v: string) => `/brand/${kind}/${encodeURIComponent(v)}?library=${encodeURIComponent(library)}`
  return (
    <div className="br-page">
      <div className="br-tools">
        <h1><bdi>{name}</bdi></h1>
        <LinkButton size="sm" variant="ghost" to={here + '?view=all'}>{t('All titles')}</LinkButton>
        {tools}
      </div>
      <Continue library={library} />
      {categories.map((c) => <Shelf key={c.key} library={library} genre={c.name} count={c.count} all={to('genre', c.name)} />)}
      <Tiles title={t('Collections')} tiles={value.collections.map((c) => ({ name: c.name, count: c.count, to: c.id ? '/collections/' + encodeURIComponent(c.id) : to('series', c.name) }))} />
      <Tiles title={t('Studios')} tiles={value.studios.map((s) => ({ name: s.name, count: s.count, to: brand('studio', s.name) }))} />
      <Tiles title={t('Networks')} tiles={value.networks.map((s) => ({ name: s.name, count: s.count, to: brand('network', s.name) }))} />
      <Tiles title={t('Listed on')} tiles={value.services.map((s) => ({ name: s.label, count: s.count, to: to('service', s.value) }))} />
    </div>
  )
}

function Card({ item, wide }: { item: Item; wide: boolean }) {
  // A look whose cards lie on their side gets the title's wide picture; a title with none keeps its poster, cut to fit.
  const across = wide ? item.pictures?.backdrop || item.pictures?.thumbnail : undefined
  const picture = across || item.pictures?.poster
  return (
    <Link className={wide ? 'card wide' : 'card'} to={(item.kind === 'show' ? '/show/' : '/item/') + encodeURIComponent(item.id)}>
      <div className="poster">{picture && <img src={BASE + getPicturePath(picture, { w: across ? 640 : 400 })} alt="" loading="lazy" />}</div>
      <div className="title"><bdi>{item.title}</bdi></div>
      {item.year ? <div className="sub">{item.year}</div> : null}
    </Link>
  )
}

function Row({ title, items, more }: { title: string; items: Item[]; more?: ReactNode }) {
  const wide = wideCards(useCardSet())
  return (
    <section className="hub" aria-label={title}>
      <div className="hub-head"><h2><bdi>{title}</bdi></h2>{more}</div>
      <div className="row">{items.map((i) => <Card key={i.id} item={i} wide={wide} />)}</div>
    </section>
  )
}

function Continue({ library }: { library: string }) {
  const { http } = useSession()
  const { value } = useReload(() => listContinueWatching(http, { limit: 100 }))
  const items = value?.items.filter((i) => i.libraryId === library) ?? []
  return items.length ? <Row title={t('Continue watching')} items={items} /> : null
}

function Shelf({ library, genre, count, all }: { library: string; genre: string; count: number; all: string }) {
  const { http } = useSession()
  const box = useRef<HTMLDivElement | null>(null)
  const [page, setPage] = useState<BrowsePage | null>(null)
  useEffect(() => {
    const el = box.current
    if (!el) return
    let on = true
    const seen = new IntersectionObserver((entries) => {
      if (!entries.some((e) => e.isIntersecting)) return
      seen.disconnect()
      browseTitles(http, { library, genre, limit: ROW }).then((p) => { if (on) setPage(p) }, () => { if (on) setPage({ items: [], total: 0 }) })
    }, { rootMargin: '600px' })
    seen.observe(el)
    return () => { on = false; seen.disconnect() }
  }, [http, library, genre])
  if (page && !page.items.length) return null
  return (
    <div ref={box} className={page ? undefined : 'br-wait'}>
      {page && <Row title={genre} items={page.items} more={<Link to={all}>{count > ROW ? t('See all {count}', { count: num(count) }) : t('See all')}</Link>} />}
    </div>
  )
}

function Tiles({ title, tiles }: { title: string; tiles: { name: string; count: number; to: string }[] }) {
  if (!tiles.length) return null
  return (
    <section className="hub" aria-label={title}>
      <div className="hub-head"><h2>{title}</h2></div>
      <ul className="br-tiles">
        {tiles.map((x) => <li key={x.to}><Link to={x.to}><b><bdi>{x.name}</bdi></b><span className="muted">{tn('{count} title', '{count} titles', x.count)}</span></Link></li>)}
      </ul>
    </section>
  )
}
