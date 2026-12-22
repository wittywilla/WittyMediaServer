// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// /photo/:item: one photo over the whole window, with the ones before and after it in its library, zoom, a slideshow and
// what is known about it. The grids are the server's own pages.

import { usePageTarget } from '../remote/RemoteProvider'
import { useCallback, useEffect, useState } from 'react'
import { useNavigate, useParams } from 'react-router-dom'
import { date, t } from '../../i18n'
import { Button, LinkButton } from '../../ui/Button'
import { Sheet } from '../../ui/Overlay'
import { getItem, getPicturePath, listItems, type Item } from '../api/client.generated'
import { BASE, type Http } from '../api/http'
import { playPath } from '../player/media'
import { useSession } from '../session'
import { useTitle } from '../ui/a11y'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { Shell, useLeave, useReadingKeys, useSwipe } from './shell'

const EVERY_MS = 5000
const SHOWN = new Set(['album', 'artist', 'show', 'season'])

// A library's pictures, newest first, read a page at a time and kept while the viewer moves through them.
type Roll = { items: Item[]; cursor?: string; done: boolean }
let kept: { http: Http; library: string; roll: Roll } | null = null

async function more(http: Http, library: string, roll: Roll): Promise<Roll> {
  if (roll.done) return roll
  const got = await listItems(http, { library, sort: 'added', descending: true, limit: 200, ...(roll.cursor ? { cursor: roll.cursor } : {}) })
  return { items: [...roll.items, ...got.items.filter((x) => !SHOWN.has(x.kind))], cursor: got.nextCursor, done: !got.nextCursor }
}

/** The list with `item` in it and something after it, as far as the library has. */
async function around(http: Http, item: Item): Promise<Roll> {
  let roll: Roll = kept && kept.http === http && kept.library === item.libraryId ? kept.roll : { items: [], done: false }
  const found = () => roll.items.findIndex((x) => x.id === item.id)
  for (let n = 0; n < 50 && !roll.done && (found() < 0 || found() >= roll.items.length - 1); n++) roll = await more(http, item.libraryId, roll)
  kept = { http, library: item.libraryId, roll }
  return roll
}

export function PhotoRoute() {
  const { item: id = '' } = useParams()
  const { http } = useSession()
  const nav = useNavigate()
  const leave = useLeave(id)
  const [item, setItem] = useState<Item | null>(null)
  const [roll, setRoll] = useState<Roll | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [again, setAgain] = useState(0)
  const [zoom, setZoom] = useState(1)
  const [playing, setPlaying] = useState(false)
  const [details, setDetails] = useState(false)
  const [broken, setBroken] = useState(false)

  useEffect(() => {
    let on = true
    setFailed(null); setBroken(false); setZoom(1)
    getItem(http, id).then(async (i) => {
      if (!on) return
      setItem(i)
      const r = await around(http, i).catch(() => null)
      if (on) setRoll(r)
    }, (e) => { if (on) setFailed(e) })
    return () => { on = false }
  }, [http, id, again])
  useTitle(item?.title ?? t('Photo'))

  const here = item?.id === id ? item : null
  const at = roll ? roll.items.findIndex((x) => x.id === id) : -1
  const before = at > 0 ? roll!.items[at - 1] : undefined
  const after = at >= 0 ? roll!.items[at + 1] : undefined
  const open = useCallback((to: Item | undefined) => { if (to) nav(`/photo/${encodeURIComponent(to.id)}`, { replace: true }) }, [nav])
  const next = () => open(after)
  const previous = () => open(before)
  usePageTarget('photo', id, { next, previous, stop: leave, playing, setPlaying })
  useReadingKeys({
    next, previous, first: () => open(roll?.items[0]), last: () => open(roll?.items[roll.items.length - 1]),
    leave: () => (details ? setDetails(false) : leave()),
  }, document.documentElement.dir === 'rtl', zoom > 1)
  const swipe = useSwipe(() => { if (zoom === 1) next() }, () => { if (zoom === 1) previous() }, document.documentElement.dir === 'rtl')

  // The slideshow goes round, and waits while its details are read or the window is out of sight.
  useEffect(() => {
    if (!playing || !here || details) return
    const timer = window.setTimeout(() => { if (!document.hidden) open(after ?? roll?.items[0]) }, EVERY_MS)
    return () => window.clearTimeout(timer)
  }, [playing, here, details, after, roll, open])

  // The next picture is fetched ahead.
  const picture = (i: Item) => i.pictures?.poster ?? i.pictures?.thumbnail ?? i.pictures?.backdrop
  useEffect(() => { const p = after && picture(after); if (p) new Image().src = BASE + getPicturePath(p) }, [after])

  const shot = here ? picture(here) : undefined
  return (
    <Shell title={here?.title ?? t('Photo')} leave={leave} theme="night" tools={<>
      <Button variant="ghost" size="sm" disabled={zoom <= 1} onClick={() => setZoom((z) => Math.max(1, z - 0.5))}>{t('Zoom out')}</Button>
      <Button variant="ghost" size="sm" disabled={zoom >= 4} onClick={() => setZoom((z) => Math.min(4, z + 0.5))}>{t('Zoom in')}</Button>
      <Button variant="ghost" size="sm" aria-pressed={playing} onClick={() => setPlaying((p) => !p)}>{t('Slideshow')}</Button>
      <Button variant="ghost" size="sm" disabled={!here} onClick={() => setDetails(true)}>{t('Details')}</Button>
    </>} foot={<div className="rd-turn">
      <Button variant="ghost" size="sm" disabled={!before} onClick={previous}>{t('Previous')}</Button>
      <span className="rd-where">{at >= 0 ? t('Photo {n}', { n: at + 1 }) : ''}</span>
      <Button variant="ghost" size="sm" disabled={!after} onClick={next}>{t('Next')}</Button>
    </div>}>
      {failed ? <LoadFailed what={t('This photo')} why={why(failed)} retry={() => setAgain((n) => n + 1)} />
        : !here ? <Spinner />
        : (
          <div data-pans={zoom > 1 || undefined} className={'rd-photo' + (zoom > 1 ? ' zoomed' : '')} tabIndex={0} aria-label={here.title} {...swipe}>
            {here.motion && zoom === 1 && !playing
              ? <video className="rd-shot" src={here.motion} muted loop playsInline controls poster={shot ? BASE + getPicturePath(shot) : undefined} aria-label={here.title} />
              : shot && !broken
                ? <img className="rd-shot" src={BASE + getPicturePath(shot)} alt={here.title} draggable={false} style={zoom > 1 ? { inlineSize: `${zoom * 100}%`, maxInlineSize: 'none', maxBlockSize: 'none' } : undefined} onError={() => setBroken(true)} />
                : <div className="rd-over" role="alert"><p>{t('This picture couldn’t be shown.')}</p></div>}
          </div>
        )}
      {details && here && (
        <Sheet title={t('Details')} onClose={() => setDetails(false)}>
          <dl className="rd-facts">
            <dt>{t('Name')}</dt><dd>{here.title}</dd>
            {here.year !== undefined && <><dt>{t('Year')}</dt><dd>{here.year}</dd></>}
            <dt>{t('Added')}</dt><dd>{date(new Date(here.addedAt))}</dd>
            {here.overview && <><dt>{t('Description')}</dt><dd>{here.overview}</dd></>}
          </dl>
          {!!here.runtimeMs && <LinkButton to={playPath(here.id)}>{t('Play video')}</LinkButton>}
        </Sheet>
      )}
    </Shell>
  )
}
