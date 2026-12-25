// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The Legal page: terms of use, who is responsible for what, and what leaves this server. The words are the server's own
// (crates/wms-diag/data/legal.json, which the other apps read from it). In Settings for anyone signed in, and at /legal
// for anyone at all.
import { LanguageGlobe } from './language/corner'
import type { ReactNode } from 'react'
import { Link } from 'react-router-dom'
import legal from '../../../crates/wms-diag/data/legal.json'
import { WebLink } from '../components/WebLink'
import { language, t, tx } from '../i18n'
import { OwnerNotice } from './OwnerNotice'
import { useSession } from './session'
import { useHeadingFocus, useTitle } from './ui/a11y'
import './legal.css'
import { Brand, BrandMark, PageHead, Section } from './ui/parts'
import { useTvMode } from '../tvmode/mode'

// **bold**, [text](address) and [[FILL IN: what to write]]: all the markup legal.json uses.
const INLINE = /\*\*(.+?)\*\*|\[\[FILL IN: ([^\]]+)\]\]|\[([^\]]+)\]\(([^)\s]+)\)/g

function Inline({ text }: { text: string }) {
  const out: ReactNode[] = []
  let at = 0
  for (const m of text.matchAll(INLINE)) {
    if (m.index > at) out.push(text.slice(at, m.index))
    const key = out.length
    if (m[1]) out.push(<b key={key}>{m[1]}</b>)
    else if (m[2]) out.push(<mark key={key} className="legal-fill">{t('[To be filled in: {what}]', { what: m[2] })}</mark>)
    else if (m[4].startsWith('/')) {
      // A settings page keeps its words, without the link: not everyone reading this can open one.
      if (m[4].startsWith('/settings/')) out.push(m[3])
      else out.push(<Link key={key} to={m[4]}>{m[3]}</Link>)
    } else out.push(<WebLink key={key} href={m[4]}>{m[3]}</WebLink>)
    at = m.index + m[0].length
  }
  if (at < text.length) out.push(text.slice(at))
  return <>{out}</>
}

/** A remote moves from one stop to the next, so on a TV each piece of a long text is one: none of it is jumped over. */
const useReadingStop = () => (useTvMode() ? 0 : undefined)

function Body({ lines }: { lines: string[] }) {
  const stop = useReadingStop()
  // Lines starting with "- " are bullets; neighbours make one list. Each runs the way its own words do: they are in
  // English until someone has translated them, whatever the page is in.
  const out: ReactNode[] = []
  let bullets: string[] = []
  const flush = () => {
    if (bullets.length) out.push(<ul key={out.length}>{bullets.map((b) => <li key={b} dir="auto" tabIndex={stop}><Inline text={b} /></li>)}</ul>)
    bullets = []
  }
  for (const l of lines) {
    if (l.startsWith('- ')) { bullets.push(l.slice(2)); continue }
    flush()
    out.push(<p key={out.length} dir="auto" tabIndex={stop}><Inline text={l} /></p>)
  }
  flush()
  return <>{out}</>
}

function Services() {
  const stop = useReadingStop()
  return (
    <ul className="legal-services" aria-label={t('Outside services and what each one receives')}>
      {legal.services.map((s) => (
        <li key={s.name} tabIndex={stop}>
          <b>{s.name}</b>
          <dl>
            <div><dt>{t('Receives')}</dt><dd>{s.gets}</dd></div>
            <div><dt>{t('When')}</dt><dd>{s.when}</dd></div>
            <div><dt>{t('Control')}</dt><dd>{s.control}</dd></div>
          </dl>
        </li>
      ))}
    </ul>
  )
}

function Doc() {
  return (
    <div className="legal-doc">
      {language() !== 'en' && <p>{t('This page is in English for now.')}</p>}
      <nav className="legal-toc" aria-label={t('On this page')}>
        <ul>{legal.sections.map((s) => <li key={s.id}><a href={`#${s.id}`} onClick={(e) => { e.preventDefault(); document.getElementById(s.id)?.scrollIntoView({ block: 'start' }) }}>{tx(s.title)}</a></li>)}</ul>
      </nav>
      <OwnerNotice />
      {legal.sections.map((s) => (
        <Section key={s.id} id={s.id} title={tx(s.title)}>
          <div className="set-prose"><Body lines={s.body} /></div>
          {s.id === 'privacy' && <Services />}
        </Section>
      ))}
      <p className="legal-updated muted">{t('Last changed {date}. This page is plain-language information, not legal advice.', { date: legal.updated })}</p>
    </div>
  )
}

export function LegalSettings() {
  return <><PageHead title={t('Legal')} desc={t('Terms of use, who’s responsible for what, what leaves this server, and the notices the law or a license asks for.')} /><Doc /></>
}

export function PublicLegal() {
  const { server } = useSession()
  useTitle(t('Legal'))
  useHeadingFocus('legal')
  return (
    <div className="legal-public">
      <LanguageGlobe />
      <header className="legal-public-head">
        <Link to="/" className="back-link">{t('Back to the sign-in page')}</Link>
        <div className="brand"><BrandMark server={server} /><Brand server={server} /></div>
        <h1>{t('Legal')}</h1>
      </header>
      <main id="main" tabIndex={-1}><Doc /></main>
    </div>
  )
}
