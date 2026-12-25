// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { LanguageGlobe } from '../language/corner'
import { useEffect, useMemo, useRef, useState } from 'react'
import { Link, NavLink, Route, Routes, useLocation, useParams, useSearchParams } from 'react-router-dom'
import { allGuides, GROUPS, guideBySlug, loadGuide, slugOf, type Guide } from '../../help/guides'
import { GuideBody } from '../../help/GuideBody'
import { parse, plain, type Block } from '../../help/markdown'
import { search, type Hit } from '../../help/search'
import { IconLeft, IconRight, IconSearch } from '../../icons'
import { useSession } from '../session'
import { useHeadingFocus, useTitle } from '../ui/a11y'
import { Spinner } from '../ui/parts'
import { t, tk, tn, tx } from '../../i18n'
import '../../help/help.css'
import { sentenceLink } from '../../ui/sentenceLink'

// Help: the guides from docs/, built into the web app, so it all works with no internet and
// with no module installed. Anyone can read it, signed in or not, since the guides are public.
// /help is the list and the search, /help/<guide> is a guide.

// The settings pages this app has: a guide's "Settings → Libraries" leads there, and names the rest.
const PAGES = { Libraries: 'libraries', Network: 'general', Profiles: 'people', 'Sign-in & security': 'account', Activity: 'tasks', Backup: 'backup', Updates: 'updates', 'Data folder': 'data-folder', About: 'about' }

export default function HelpPage() {
  const { me, server } = useSession()
  const { guide } = useParams()
  const [params, setParams] = useSearchParams()
  const q = params.get('q') ?? ''
  const current = guide ? guideBySlug(guide) : undefined
  const setQ = (v: string) => setParams(v ? { q: v } : {}, { replace: true })
  const onGuide = !!guide && !q
  return (
    <div className={'help' + (onGuide ? ' on-guide' : '')}>
      <nav className="help-side" aria-label={t('Help')}>
        <div className="help-side-title"><Link to="/help">{t('Help')}</Link></div>
        {GROUPS.map((g) => (
          <div key={g.title} className="help-side-group">
            <div className="help-side-head">{tx(g.title)}</div>
            {g.guides.map((it) => <NavLink key={it.file} to={`/help/${slugOf(it.file)}`} className="help-side-link">{tx(it.title)}</NavLink>)}
          </div>
        ))}
      </nav>
      <div className="help-main">
        <SearchBox q={q} onChange={setQ} />
        {q ? <Results q={q} />
          : !guide ? <Index version={server.version ?? ''} />
          : current ? <GuideView guide={current} signedIn={!!me} />
          : <NotFound />}
      </div>
    </div>
  )
}

// The same page for someone with no account here yet, or in the middle of setting up.
export function PublicHelp() {
  const { pathname } = useLocation()
  useHeadingFocus(pathname)
  return (
    <div className="help-public">
      <LanguageGlobe />
      <header className="help-public-head"><Link to="/" className="back-link">{t('Back to the sign-in page')}</Link></header>
      <main id="main" tabIndex={-1}>
        {/* Its own routes: this page stands outside the app's, and the guide's name comes from the address. */}
        <Routes>
          <Route path="/help/:guide" element={<HelpPage />} />
          <Route path="*" element={<HelpPage />} />
        </Routes>
      </main>
    </div>
  )
}

function SearchBox({ q, onChange }: { q: string; onChange: (v: string) => void }) {
  const [text, setText] = useState(q)
  useEffect(() => { setText(q) }, [q])
  useEffect(() => {
    if (text === q) return
    const timer = setTimeout(() => onChange(text.trim()), 200)
    return () => clearTimeout(timer)
  }, [text]) // eslint-disable-line react-hooks/exhaustive-deps
  return (
    <div className="search help-search" role="search">
      <IconSearch />
      <input aria-label={t('Search help')} type="search" placeholder={t('Search help…')} value={text} onChange={(e) => setText(e.target.value)} />
    </div>
  )
}

function Index({ version }: { version: string }) {
  useTitle(t('Help'))
  const start = [
    { to: 'getting-started', title: t('New here?'), about: t('Start with Getting started.') },
    { to: 'troubleshooting', title: t('Something’s wrong?'), about: t('Look it up by what you’re seeing.') },
    { to: 'settings', title: t('Looking for a setting?'), about: t('Every settings page, one by one.') },
  ]
  const groups = [{ title: t('Start'), rows: start }, ...GROUPS.map((g) => ({ title: tx(g.title), rows: g.guides.map((it) => ({ to: slugOf(it.file), title: tx(it.title), about: tx(it.about) })) }))]
  return (
    <>
      <h1 className="help-results-title">{t('Guides')}</h1>
      <p className="muted">{version ? t('Everything about this server, built in. It works with no internet connection, and it matches the version you’re running: {version}.', { version })
        : t('Everything about this server, built in. It works with no internet connection, and it matches the version you’re running.')}</p>
      {groups.map((g) => (
        <section key={g.title} className="help-group" aria-label={g.title}>
          <h2>{g.title}</h2>
          <ul className="help-hits">{g.rows.map((r) => <li key={r.to}><Link to={`/help/${r.to}`} className="help-row"><b>{r.title}</b><span>{r.about}</span></Link></li>)}</ul>
        </section>
      ))}
    </>
  )
}

function Results({ q }: { q: string }) {
  useTitle(t('Search help'))
  const [hits, setHits] = useState<Hit[] | null>(null)
  const [failed, setFailed] = useState(false)
  useEffect(() => {
    let live = true
    setFailed(false)
    search(q).then((h) => { if (live) setHits(h) }).catch(() => { if (live) setFailed(true) })
    return () => { live = false }
  }, [q])
  if (failed) return <p role="status">{t('The search couldn’t load the guides. You can still pick one from the list.')}</p>
  if (!hits) return <div role="status" aria-label={t('Searching')}><Spinner /></div>
  return (
    <>
      <h1 className="help-results-title">{t('Search help')}</h1>
      <p className="muted" role="status">{hits.length === 0 ? t('Nothing found for “{query}”. Try fewer words, or a different word for the same thing.', { query: q })
        : hits.length === 40 ? t('{count} or more places for “{query}”', { count: hits.length, query: q })
        : tn('{count} place for “{query}”', '{count} places for “{query}”', hits.length, { query: q })}</p>
      <ul className="help-hits">
        {hits.map((h) => (
          <li key={h.to}>
            <Link to={h.to} className="help-row">
              <b>{h.heading === h.guide.title ? tx(h.guide.title) : `${tx(h.guide.title)}: ${h.heading}`}</b>
              <span>{h.before}{h.match && <mark>{h.match}</mark>}{h.after}</span>
            </Link>
          </li>
        ))}
      </ul>
    </>
  )
}

function NotFound() {
  useTitle(t('There’s no guide here'))
  return (
    <>
      <h1>{t('There’s no guide here')}</h1>
      <p>{t('It may have moved.')} {sentenceLink(tk('{link}, or search above.'), '/help', tk('See all the guides'))}</p>
    </>
  )
}

function GuideView({ guide, signedIn }: { guide: Guide; signedIn: boolean }) {
  const [md, setMd] = useState<{ file: string; text: string } | null>(null)
  const [err, setErr] = useState('')
  const { hash } = useLocation()
  useEffect(() => {
    let live = true
    setErr('')
    loadGuide(guide).then((text) => { if (live) setMd({ file: guide.file, text }) }).catch(() => { if (live) setErr(t('This guide couldn’t be loaded. The server may have been updated: reload the page.')) })
    return () => { live = false }
  }, [guide])
  const blocks = useMemo<Block[]>(() => (md && md.file === guide.file ? parse(md.text) : []), [md, guide.file])
  useTitle(t('{title}: Help', { title: tx(guide.title) }))
  const article = useRef<HTMLElement>(null)
  useArrowScroll(article)

  // Go to the part the address names, once it's there, and tell a screen reader where it landed.
  const ready = blocks.length > 0
  useEffect(() => {
    if (!ready) return
    if (!hash) { window.scrollTo({ top: 0 }); return }
    const el = document.getElementById(decodeURIComponent(hash.slice(1)))
    if (el) { el.scrollIntoView(); el.focus({ preventScroll: true }) }
  }, [ready, hash, guide.file])

  if (err) return <p role="alert">{err}</p>
  if (!ready) return <div role="status" aria-label={t('Loading')}><Spinner /></div>

  const intro = blocks.slice(0, firstSection(blocks)).filter((b) => !isContents(b))
  const parts = blocks.filter((b): b is Extract<Block, { t: 'heading' }> => b.t === 'heading' && b.level === 2)
  const at = allGuides.indexOf(guide)
  const next = allGuides[at + 1]
  return (
    <>
      <div className="help-back"><Link to="/help" className="back-link"><IconLeft size={18} /><span>{t('All guides')}</span></Link></div>
      {/* The guides are written in English, whatever the language of the app. */}
      <article className="help-prose" ref={article} lang="en" dir="ltr">
        <GuideBody blocks={intro} signedIn={signedIn} pages={PAGES} />
        {parts.length >= 3 && (
          <details className="help-toc" open={parts.length <= 12}>
            <summary>{t('On this page')}</summary>
            <ul>{parts.map((p) => <li key={p.id}><Link to={`#${p.id}`}>{plain(p.c)}</Link></li>)}</ul>
          </details>
        )}
        <GuideBody blocks={blocks.slice(firstSection(blocks))} signedIn={signedIn} pages={PAGES} />
      </article>
      {next && (
        <p className="help-next">
          <Link to={`/help/${slugOf(next.file)}`} className="help-row"><span>{t('Next guide')}</span><b>{tx(next.title)} <IconRight size={16} /></b></Link>
        </p>
      )}
    </>
  )
}

// A list that's nothing but links to parts of the same guide.
const isContents = (b: Block) => b.t === 'list' && b.items.every((it) => it.length === 1 && it[0].t === 'p' && it[0].c.every((n) => n.t === 'link' ? n.href.startsWith('#') : n.t === 'text' && /^[\s,:;]*$/.test(n.v)) && it[0].c[0]?.t === 'link')

const firstSection = (blocks: Block[]) => {
  const i = blocks.findIndex((b, n) => n > 0 && b.t === 'heading')
  return i < 0 ? blocks.length : i
}

// A guide can be many screens of words with few links, and a remote has only arrows. So in a
// guide, up and down read on: they scroll while the next stop that way is off the screen, and
// move to it once it's in sight. tv.ts picks the nearest control on the screen, which here would
// be the bars that stay in view, so it only gets the arrows at the ends of the page and for
// moving sideways. Left and right also move a table or code too wide for the screen.
const STOPS = 'input, a[href], summary, button, [tabindex="0"]'

function useArrowScroll(article: React.RefObject<HTMLElement | null>) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.altKey || e.ctrlKey || e.metaKey) return
      const main = article.current?.closest('.help-main')
      const active = document.activeElement as HTMLElement | null
      if (!main || !active) return
      if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
        if (!active.matches('.help-table, .help-code pre') || !main.contains(active)) return
        const left = active.scrollLeft
        active.scrollLeft = left + (e.key === 'ArrowRight' ? 240 : -240)
        if (active.scrollLeft !== left) { e.preventDefault(); e.stopImmediatePropagation() }
        return
      }
      if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return
      if (!main.contains(active) && active !== document.body && active.id !== 'main') return
      const down = e.key === 'ArrowDown'
      const h = window.innerHeight
      const stops = Array.from(main.querySelectorAll<HTMLElement>(STOPS)).filter((n) => n.getBoundingClientRect().height > 0)
      const at = stops.indexOf(active)
      let next: HTMLElement | undefined
      if (at >= 0) next = stops[at + (down ? 1 : -1)]
      else {
        // From a heading, or the page itself: the first stop past it, or past the screen's edge.
        const from = main.contains(active) ? active.getBoundingClientRect() : null
        next = down
          ? stops.find((n) => n.getBoundingClientRect().top >= (from ? from.bottom - 1 : 0))
          : stops.filter((n) => n.getBoundingClientRect().bottom <= (from ? from.top + 1 : h)).pop()
      }
      const box = next?.getBoundingClientRect()
      const inSight = !!box && (down ? box.top < h * 0.9 : box.bottom > h * 0.1)
      const canScroll = down ? document.documentElement.scrollHeight - window.scrollY - h > 1 : window.scrollY > 0
      if (!next && !canScroll) return
      e.preventDefault()
      e.stopImmediatePropagation()
      if (next && (inSight || !canScroll)) {
        next.focus({ preventScroll: true })
        next.scrollIntoView({ block: 'nearest' })
      } else window.scrollBy({ top: (down ? 1 : -1) * Math.round(h * 0.6) })
    }
    window.addEventListener('keydown', onKey, true)
    return () => window.removeEventListener('keydown', onKey, true)
  }, [article])
}
