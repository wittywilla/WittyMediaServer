// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A book with chapters: pages or one long scroll, its contents, search inside it, and the text as this person likes it.

import { ReadAloudButton } from './ReadAloud'
import { usePageTarget } from '../remote/RemoteProvider'
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type FormEvent, type MouseEvent } from 'react'
import { t, tn } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input, Select, Switch } from '../../ui/Field'
import { Sheet } from '../../ui/Overlay'
import { getReaderChapterPath, reportClientErrors, searchReader, type Reading, type ReaderHit } from '../api/client.generated'
import { useSession } from '../session'
import { Spinner } from '../ui/parts'
import { why } from '../words'
import { Bookmarks } from './Bookmarks'
import { fromLocator, locator, resolveHref, rtlLanguage } from './model'
import { usePrefs, type ReadPrefs } from './prefs'
import { chapterNodes, findQuote } from './sanitize'
import { refusalOf, RefusalWords } from './refusal'
import { Shell, useLeave, usePlace, useReadingKeys, useSwipe } from './shell'

type Target = { fraction?: number; anchor?: string; quote?: { quote: string; prefix: string } }

export function TextBook({ item, reading, start }: { item: string; reading: Reading; start: number }) {
  const { http } = useSession()
  const spine = reading.spine!
  const [prefs, setPrefs] = usePrefs(reading.module)
  const leave = useLeave(item)
  const keep = usePlace(item)
  const at = useRef(fromLocator(start, spine.length))
  const [chapter, setChapter] = useState(at.current.chapter)
  const [page, setPage] = useState(0)
  const [pages, setPages] = useState(1)
  const [ready, setReady] = useState(-1)
  const [failed, setFailed] = useState<unknown>(null)
  const [again, setAgain] = useState(0)
  const [panel, setPanel] = useState<'contents' | 'search' | 'display' | 'bookmarks' | null>(null)
  const frame = useRef<HTMLDivElement | null>(null)
  const box = useRef<HTMLDivElement | null>(null)
  const text = useRef<HTMLDivElement | null>(null)
  const target = useRef<Target>({ fraction: at.current.fraction })
  const rtl = prefs.rtl[item] ?? rtlLanguage(reading.language)
  const paged = prefs.flow === 'paged'
  const reported = useRef(false)

  const GAP = 48
  const step = () => (box.current?.clientWidth ?? 0) + GAP

  const show = useCallback((n: number, count: number, smooth = false) => {
    const el = box.current
    if (!el) return
    const to = Math.min(Math.max(0, n), count - 1)
    const calm = window.matchMedia('(prefers-reduced-motion: reduce)').matches
    el.scrollTo({ left: (rtl ? -1 : 1) * to * step(), behavior: smooth && !calm ? 'smooth' : 'auto' })
    setPage(to)
    at.current = { chapter: at.current.chapter, fraction: to / count }
    keep(locator(at.current.chapter, to / count), at.current.chapter === spine.length - 1 && to === count - 1)
  }, [rtl, keep, spine.length])

  // Lays the chapter out and goes to the place asked for, or back to where the person was.
  const place = useCallback(() => {
    const el = box.current, body = text.current
    if (!el || !body) return
    const to = target.current
    target.current = {}
    let found: Element | Range | null = null
    if (to.anchor) found = body.querySelector(`[data-id="${CSS.escape(to.anchor)}"]`)
    if (to.quote) {
      found = findQuote(body, to.quote.quote, to.quote.prefix)
      if (found) { const sel = window.getSelection(); sel?.removeAllRanges(); sel?.addRange(found as Range) }
    }
    const fraction = to.fraction ?? at.current.fraction
    if (paged) {
      const width = step()
      const count = Math.max(1, Math.ceil((el.scrollWidth + GAP) / width - 0.01))
      setPages(count)
      let n = Math.floor(fraction * count + 0.001)
      if (found) {
        const a = found.getBoundingClientRect(), b = el.getBoundingClientRect()
        const offset = rtl ? b.right - a.right - el.scrollLeft : a.left - b.left + el.scrollLeft
        n = Math.floor((offset + 2) / width)
      }
      show(n, count)
    } else {
      setPages(1)
      setPage(0)
      if (found) {
        const a = found.getBoundingClientRect(), b = el.getBoundingClientRect()
        el.scrollTop += a.top - b.top - el.clientHeight / 3
      } else el.scrollTop = fraction * el.scrollHeight
      const c = at.current.chapter
      keep(locator(c, el.scrollTop / Math.max(1, el.scrollHeight)), c === spine.length - 1 && el.scrollTop + el.clientHeight >= el.scrollHeight - 4)
    }
  }, [paged, rtl, show, keep, spine.length])

  useEffect(() => {
    let on = true
    setFailed(null)
    setReady(-1)
    at.current = { chapter, fraction: target.current.fraction ?? 0 }
    http.raw('GET', getReaderChapterPath(item, { path: spine[chapter] })).then((r) => r.text()).then((html) => {
      if (!on || !text.current) return
      text.current.replaceChildren(chapterNodes(html, item))
      setReady(chapter)
    }).catch((e) => {
      if (!on) return
      setFailed(e)
      if (!reported.current) {
        reported.current = true
        void reportClientErrors(http, { app: 'web', events: [{ level: 'warn', kind: 'reader', message: 'a chapter could not be loaded', module: reading.module }] }).catch(() => {})
      }
    })
    return () => { on = false }
  }, [http, item, chapter, again]) // eslint-disable-line react-hooks/exhaustive-deps

  useLayoutEffect(() => { if (ready === chapter) place() }, [ready, prefs.flow, prefs.size, prefs.line, prefs.margin, rtl]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    // Pictures and a resized window move the text; the place in it stays.
    const el = box.current, body = text.current
    if (!el || !body) return
    let raf = 0
    const redo = () => { cancelAnimationFrame(raf); raf = requestAnimationFrame(() => { if (ready === chapter) place() }) }
    const watch = new ResizeObserver(redo)
    watch.observe(el)
    body.addEventListener('load', redo, true)
    return () => { watch.disconnect(); body.removeEventListener('load', redo, true); cancelAnimationFrame(raf) }
  }, [ready, chapter, place])

  const goChapter = (c: number, to: Target = { fraction: 0 }) => {
    if (c < 0 || c >= spine.length) return
    target.current = to
    if (c === chapter) place()
    else setChapter(c)
  }
  const next = () => {
    if (ready !== chapter) return
    const el = box.current!
    if (paged) { if (page + 1 < pages) show(page + 1, pages, true); else goChapter(chapter + 1) }
    else if (el.scrollTop + el.clientHeight >= el.scrollHeight - 4) goChapter(chapter + 1)
    else el.scrollBy({ top: el.clientHeight * 0.9 })
  }
  const previous = () => {
    if (ready !== chapter) return
    const el = box.current!
    if (paged) { if (page > 0) show(page - 1, pages, true); else goChapter(chapter - 1, { fraction: 0.9999 }) }
    else if (el.scrollTop <= 0) goChapter(chapter - 1, { fraction: 0.9999 })
    else el.scrollBy({ top: -el.clientHeight * 0.9 })
  }
  usePageTarget('book', item, { next, previous, stop: leave })
  useReadingKeys({ next, previous, first: () => goChapter(0), last: () => goChapter(spine.length - 1, { fraction: 0.9999 }), leave: () => (panel ? setPanel(null) : leave()) }, rtl, !paged)
  const swipe = useSwipe(next, previous, rtl)

  const scrolled = () => {
    const el = box.current
    if (paged || !el || ready !== chapter) return
    const fraction = el.scrollTop / Math.max(1, el.scrollHeight)
    const end = chapter === spine.length - 1 && el.scrollTop + el.clientHeight >= el.scrollHeight - 4
    at.current = { chapter, fraction }
    keep(locator(chapter, fraction), end)
  }

  const goHref = (href: string, from: string) => {
    const to = resolveHref(href, from)
    const c = spine.indexOf(to.path)
    if (c < 0) return
    setPanel(null)
    goChapter(c, to.anchor ? { anchor: to.anchor } : { fraction: 0 })
  }
  // Links inside the book go inside the book; a link anywhere else does nothing.
  const clicked = (e: MouseEvent) => {
    const a = (e.target as Element).closest('a[data-href]')
    if (!a) return
    e.preventDefault()
    const href = a.getAttribute('data-href')!
    if (!/^[a-z][a-z0-9+.-]*:/i.test(href) || href.startsWith('wkres:')) goHref(href.replace(/^wkres:/, '/'), spine[chapter])
  }

  const percent = Math.round(((chapter + (paged ? page / pages : 0)) / spine.length) * 100)
  return (
    <Shell title={reading.title} leave={leave} theme={prefs.theme} tools={<>
      {!!reading.toc?.length && <Button variant="ghost" size="sm" onClick={() => setPanel('contents')}>{t('Contents')}</Button>}
      <ReadAloudButton item={item} turnTo={(ms) => { const to = fromLocator(ms / 1000, spine.length); goChapter(to.chapter, { fraction: to.fraction }) }} />
      <Button variant="ghost" size="sm" onClick={() => setPanel('search')}>{t('Search')}</Button>
      <Button variant="ghost" size="sm" onClick={() => setPanel('bookmarks')}>{t('Bookmarks')}</Button>
      <Button variant="ghost" size="sm" onClick={() => setPanel('display')}>{t('Display')}</Button>
    </>} foot={<>
      <Button variant="ghost" size="sm" onClick={previous}>{t('Previous')}</Button>
      <span className="rd-where" role="status">
        {t('Chapter {n} of {total}', { n: chapter + 1, total: spine.length })}
        {paged && <> · {t('Page {n} of {total}', { n: page + 1, total: pages })}</>} · {t('{n}%', { n: percent })}
      </span>
      <Button variant="ghost" size="sm" onClick={next}>{t('Next')}</Button>
    </>}>
      <div ref={frame} className="rd-text-frame" style={{ '--rd-margin': prefs.margin + '%' } as CSSProperties} {...swipe}>
        <div ref={box} className={'rd-text-box ' + (paged ? 'rd-paged' : 'rd-scroll')} dir={rtl ? 'rtl' : 'ltr'} tabIndex={0} aria-label={t('Book text')} onScroll={scrolled}>
          <article ref={text} className="rd-text" lang={reading.language} onClick={clicked} style={{ fontSize: prefs.size + '%', lineHeight: prefs.line }} />
          {!paged && ready === chapter && chapter + 1 < spine.length && <p className="rd-more"><Button onClick={() => goChapter(chapter + 1)}>{t('Next chapter')}</Button></p>}
        </div>
        {failed ? <div className="rd-over" role="alert">{refusalOf(failed) ? <RefusalWords of={refusalOf(failed)!} /> : <p>{t('This chapter couldn’t be loaded.')} {why(failed)}</p>}<Button onClick={() => setAgain((n) => n + 1)}>{t('Try again')}</Button></div>
          : ready !== chapter && <div className="rd-over"><Spinner /></div>}
      </div>
      {panel === 'contents' && (
        <Sheet title={t('Contents')} onClose={() => setPanel(null)}>
          <ul className="rd-list">
            {reading.toc!.map((e, n) => {
              const depth = Math.floor((e.title.length - e.title.trimStart().length) / 2)
              return <li key={n}><button type="button" className="btn ghost rd-entry" style={{ paddingInlineStart: `${1 + depth}rem` }}
                aria-current={resolveHref(e.href, '').path === spine[chapter] ? 'location' : undefined} onClick={() => goHref('/' + e.href, '')}>{e.title.trim()}</button></li>
            })}
          </ul>
        </Sheet>
      )}
      {panel === 'bookmarks' && <Bookmarks item={item} close={() => setPanel(null)}
        here={() => locator(at.current.chapter, at.current.fraction)}
        describe={(p) => { const to = fromLocator(p, spine.length); return t('Chapter {n}, {percent}%', { n: to.chapter + 1, percent: Math.round(to.fraction * 100) }) }}
        go={(p) => { const to = fromLocator(p, spine.length); goChapter(to.chapter, { fraction: to.fraction }) }} />}
      {panel === 'search' && <Search item={item} close={() => setPanel(null)} go={(h) => { setPanel(null); goChapter(h.chapter, { quote: h }) }} />}
      {panel === 'display' && <Display prefs={prefs} change={setPrefs} rtl={rtl} setRtl={(on) => setPrefs({ rtl: { ...prefs.rtl, [item]: on } })} close={() => setPanel(null)} />}
    </Shell>
  )
}

function Search({ item, close, go }: { item: string; close: () => void; go: (h: ReaderHit) => void }) {
  const { http } = useSession()
  const [q, setQ] = useState('')
  const [hits, setHits] = useState<ReaderHit[] | null>(null)
  const [busy, setBusy] = useState(false)
  const [problem, setProblem] = useState<unknown>(null)
  const search = async (e: FormEvent) => {
    e.preventDefault()
    if (!q.trim()) return
    setBusy(true); setProblem(null)
    try { setHits((await searchReader(http, item, { q: q.trim() })).hits) }
    catch (x) { setProblem(x) }
    finally { setBusy(false) }
  }
  return (
    <Sheet title={t('Search in this book')} onClose={close}>
      <form onSubmit={(e) => void search(e)} role="search" className="rd-search">
        <Field label={t('Words to find')}><Input type="search" value={q} maxLength={200} onChange={(e) => setQ(e.target.value)} /></Field>
        <Button type="submit" busy={busy}>{t('Search')}</Button>
      </form>
      {!!problem && <div role="alert">{refusalOf(problem) ? <RefusalWords of={refusalOf(problem)!} /> : <p>{why(problem)}</p>}</div>}
      {hits && <p role="status">{hits.length ? tn('{count} place found', '{count} places found', hits.length) : t('Nothing found')}</p>}
      <ul className="rd-list">
        {hits?.map((h, n) => <li key={n}><button type="button" className="btn ghost rd-entry" onClick={() => go(h)}>
          <span className="muted">{t('Chapter {n}', { n: h.chapter + 1 })}</span> {h.snippet}</button></li>)}
      </ul>
    </Sheet>
  )
}

function Display({ prefs, change, rtl, setRtl, close }: { prefs: ReadPrefs; change: (c: Partial<ReadPrefs>) => void; rtl: boolean; setRtl: (on: boolean) => void; close: () => void }) {
  const range = (label: string, value: number, min: number, max: number, by: number, set: (v: number) => void) => (
    <Field label={label}><input type="range" min={min} max={max} step={by} value={value} onChange={(e) => set(Number(e.target.value))} /></Field>
  )
  return (
    <Sheet title={t('Display')} onClose={close}>
      {range(t('Text size'), prefs.size, 80, 220, 10, (size) => change({ size }))}
      {range(t('Line height'), prefs.line, 1.2, 2.4, 0.1, (line) => change({ line }))}
      {range(t('Margins'), prefs.margin, 0, 20, 2, (margin) => change({ margin }))}
      <Field label={t('Page colour')}>
        <Select value={prefs.theme} onChange={(e) => change({ theme: e.target.value as ReadPrefs['theme'] })}
          options={[{ value: 'app', label: t('As the app') }, { value: 'sepia', label: t('Sepia') }, { value: 'night', label: t('Night') }]} />
      </Field>
      <Field label={t('Layout')}>
        <Select value={prefs.flow} onChange={(e) => change({ flow: e.target.value as ReadPrefs['flow'] })}
          options={[{ value: 'paged', label: t('Pages') }, { value: 'scroll', label: t('Scrolling') }]} />
      </Field>
      <div className="rd-switch"><span id="rd-rtl">{t('Right to left')}</span><Switch checked={rtl} onChange={setRtl} labelledBy="rd-rtl" /></div>
    </Sheet>
  )
}
