// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A book of pages (a comic): one page, two side by side or one long strip, either way round. Only the pages on
// show and the next two are fetched.

import { ReadAloudButton } from './ReadAloud'
import { usePageTarget } from '../remote/RemoteProvider'
import { useCallback, useEffect, useRef, useState } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Select } from '../../ui/Field'
import { getReaderPagePath, type Reading } from '../api/client.generated'
import { BASE } from '../api/http'
import { refusalOf, RefusalWords, type Refusal } from './refusal'
import { useSession } from '../session'
import { Bookmarks } from './Bookmarks'
import { rtlLanguage, spread, turned } from './model'
import { usePrefs, type ReadPrefs } from './prefs'
import { Shell, useLeave, usePlace, useReadingKeys, useSwipe } from './shell'
import { Spinner } from '../ui/parts'

const ZOOM = [100, 125, 150, 200, 300]
const THUMBS = 8

export function PageBook({ item, reading, start }: { item: string; reading: Reading; start: number }) {
  const [prefs, setPrefs] = usePrefs(reading.module)
  const leave = useLeave(item)
  const keep = usePlace(item)
  const count = reading.pages ?? 0
  const [page, setPage] = useState(Math.max(0, Math.floor(start)))
  const [zoom, setZoom] = useState(100)
  const [thumbs, setThumbs] = useState(false)
  const [marks, setMarks] = useState(false)
  const [broken, setBroken] = useState<Record<number, number>>({})
  const rtl = prefs.rtl[item] ?? rtlLanguage(reading.language)
  const strip = prefs.comic === 'strip'
  const double = prefs.comic === 'double'
  const shown = count ? spread(Math.min(page, count - 1), count, double) : []
  const box = useRef<HTMLDivElement | null>(null)
  // A picture says nothing of why it failed, so a page that still fails is asked for once more to hear a refusal.
  const { http } = useSession()
  const [refused, setRefused] = useState<{ page: number; why: Refusal } | null>(null)
  const ask = (n: number) => void http.raw('GET', getReaderPagePath(item, String(n))).then(() => {}, (e) => { const why = refusalOf(e); if (why) setRefused({ page: n, why }) })
  const jump = useRef(true)

  const src = useCallback((n: number) => BASE + getReaderPagePath(item, String(n)) + (broken[n] ? `?try=${broken[n]}` : ''), [item, broken])

  const go = (n: number) => {
    if (!count) return
    const to = Math.min(Math.max(0, n), count - 1)
    if (to === page) return
    jump.current = true
    setPage(to)
  }
  const next = () => (strip ? go(page + 1) : go(turned(page, count, double, 1)))
  const previous = () => (strip ? go(page - 1) : go(turned(page, count, double, -1)))
  usePageTarget('book', item, { next, previous, stop: leave })
  useReadingKeys({ next, previous, first: () => go(0), last: () => go(count - 1), leave: () => (marks ? setMarks(false) : leave()) }, rtl, strip)
  const swipe = useSwipe(() => { if (zoom === 100) next() }, () => { if (zoom === 100) previous() }, rtl)

  const last = shown[shown.length - 1] ?? 0
  useEffect(() => { if (count) keep(Math.min(page, count - 1), last >= count - 1) }, [page, count, last, keep])
  useEffect(() => {
    if (!count) return
    for (const n of [last + 1, last + 2]) if (n < count) new Image().src = BASE + getReaderPagePath(item, String(n))
  }, [item, last, count])

  // A turn starts at the top of the page; in the strip, a jump scrolls to it.
  useEffect(() => {
    if (!jump.current || !count) return
    jump.current = false
    const el = box.current
    if (!el) return
    if (strip) el.querySelector(`[data-page="${page}"]`)?.scrollIntoView({ block: 'start' })
    else el.scrollTo({ top: 0 })
  }, [page, strip, count])

  // In the strip the page in the middle of the window is the place.
  useEffect(() => {
    const el = box.current
    if (!strip || !el || !count) return
    const watch = new IntersectionObserver((all) => {
      for (const x of all) if (x.isIntersecting && !jump.current) setPage(Number((x.target as HTMLElement).dataset.page))
    }, { root: el, rootMargin: '-50% 0px -50% 0px' })
    el.querySelectorAll('[data-page]').forEach((n) => watch.observe(n))
    return () => watch.disconnect()
  }, [strip, count])

  const sizes = useRef(new Map<number, string>())
  const picture = (n: number) => {
    const alt = t('Page {n} of {total}', { n: n + 1, total: count })
    return <img key={n} className="rd-img" src={src(n)} alt={alt} draggable={false}
      onLoad={(e) => sizes.current.set(n, `${e.currentTarget.naturalWidth} / ${e.currentTarget.naturalHeight}`)}
      onError={() => { if ((broken[n] ?? 0) < 2) setBroken((b) => ({ ...b, [n]: (b[n] ?? 0) + 1 })); else ask(n) }} />
  }

  const windowStart = Math.max(0, page - THUMBS)
  return (
    <Shell title={reading.title} leave={leave} theme={prefs.theme} tools={<>
      <Select inputSize="sm" aria-label={t('Page layout')} value={prefs.comic} onChange={(e) => { jump.current = true; setPrefs({ comic: e.target.value as ReadPrefs['comic'] }) }}
        options={[{ value: 'single', label: t('One page') }, { value: 'double', label: t('Two pages') }, { value: 'strip', label: t('Long strip') }]} />
      {!strip && <Select inputSize="sm" aria-label={t('Fit')} value={prefs.fit} onChange={(e) => setPrefs({ fit: e.target.value as ReadPrefs['fit'] })}
        options={[{ value: 'height', label: t('Fit height') }, { value: 'width', label: t('Fit width') }]} />}
      <Select inputSize="sm" aria-label={t('Zoom')} value={String(zoom)} onChange={(e) => setZoom(Number(e.target.value))}
        options={ZOOM.map((z) => ({ value: String(z), label: `${z}%` }))} />
      <Button variant="ghost" size="sm" aria-pressed={rtl} onClick={() => setPrefs({ rtl: { ...prefs.rtl, [item]: !rtl } })}>{t('Right to left')}</Button>
      <ReadAloudButton item={item} turnTo={(ms) => go(Math.floor(ms / 1000))} />
      <Button variant="ghost" size="sm" disabled={!count} onClick={() => setMarks(true)}>{t('Bookmarks')}</Button>
      <Button variant="ghost" size="sm" aria-pressed={thumbs} onClick={() => setThumbs((x) => !x)}>{t('Pages')}</Button>
    </>} foot={<>
      {thumbs && (
        <ol className="rd-thumbs" dir={rtl ? 'rtl' : 'ltr'} aria-label={t('Pages')}>
          {Array.from({ length: Math.max(0, Math.min(count, page + THUMBS + 1) - windowStart) }, (_, i) => windowStart + i).map((n) => (
            <li key={n}><button type="button" className="rd-thumb" aria-current={shown.includes(n) ? 'page' : undefined} aria-label={t('Page {n}', { n: n + 1 })} onClick={() => go(n)}>
              <img src={src(n)} alt="" loading="lazy" /><span>{n + 1}</span>
            </button></li>
          ))}
        </ol>
      )}
      <div className="rd-turn" dir={rtl ? 'rtl' : 'ltr'}>
        <Button variant="ghost" size="sm" onClick={previous}>{t('Previous')}</Button>
        <input type="range" className="rd-slider" min={1} max={Math.max(1, count)} value={Math.min(page + 1, Math.max(1, count))} aria-label={t('Page')} onChange={(e) => go(Number(e.target.value) - 1)} />
        <span className="rd-where" role="status">{t('Page {n} of {total}', { n: Math.min(page + 1, count), total: count })}</span>
        <Button variant="ghost" size="sm" onClick={next}>{t('Next')}</Button>
      </div>
    </>}>
      {marks && <Bookmarks item={item} close={() => setMarks(false)} here={() => Math.min(page, count - 1)}
        describe={(p) => t('Page {n}', { n: Math.floor(p) + 1 })} go={(p) => go(Math.floor(p))} />}
      {refused && (strip || shown.includes(refused.page)) && (
        <div className="rd-over" role="alert" style={{ zIndex: 1 }}>
          <RefusalWords of={refused.why} />
          <Button onClick={() => { setRefused(null); setBroken({}) }}>{t('Try again')}</Button>
        </div>
      )}
      {!count ? <Spinner /> : (
        <div ref={box} className={'rd-pages ' + (strip ? 'rd-strip' : 'rd-fit-' + prefs.fit)} tabIndex={0} aria-label={t('Pages')} data-pans={zoom > 100 || undefined} {...swipe}>
          <div className="rd-sheet" dir={rtl && !strip ? 'rtl' : 'ltr'} style={{ ['--rd-zoom' as string]: zoom / 100 }}>
            {strip
              ? Array.from({ length: count }, (_, n) => (
                  <div key={n} data-page={n} className="rd-slot" style={{ aspectRatio: sizes.current.get(n) ?? '2 / 3' }}>
                    {n >= page - 1 && n <= page + 2 && picture(n)}
                  </div>
                ))
              : shown.map(picture)}
          </div>
        </div>
      )}
    </Shell>
  )
}
