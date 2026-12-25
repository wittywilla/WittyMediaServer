// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { lazy, Suspense, useEffect, useId, useRef, useState } from 'react'
import LANGS from 'virtual:languages'
import { chooseLanguage, t, useLanguage } from '../../i18n'
import { IconGlobe } from '../../icons'
import { deviceLanguages } from '../../languages'
import { Button } from '../../ui/Button'
import { useTitle } from '../ui/a11y'
import { Chooser } from './Chooser'
import './first.css'

// Under the languages, in its own part: a page that can't have it still has its languages.
const RegionLine = lazy(() => import('./RegionLine').catch(() => ({ default: () => <></> })))

const EVERY_MS = 2600
// The heading says it in these besides the present one and the device's: the most spoken, in several scripts.
const ALSO = ['en', 'es', 'zh', 'hi', 'ar', 'fr', 'ja', 'ru', 'pt-BR', 'de']

// "Choose your language", one language after another in the same place. All of them are laid on top of each other, so
// the page never moves. Seen only: a screen reader has the heading's own words, once.
function Turning({ now }: { now: string }) {
  const [all] = useState(() => [...new Set([now, ...deviceLanguages(), ...ALSO])].slice(0, 8))
  const [at, setAt] = useState(0)
  useEffect(() => {
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) return
    // Twice round, then it rests on the present language.
    let turns = 0
    const timer = window.setInterval(() => {
      setAt((a) => (a + 1) % all.length)
      if (++turns >= all.length * 2) window.clearInterval(timer)
    }, EVERY_MS)
    return () => window.clearInterval(timer)
  }, [all])
  return (
    <span className="lang-turning" aria-hidden="true">
      {all.map((code, i) => <span key={code} lang={code} dir="auto" className={i === at ? 'on' : undefined}>{LANGS[code].choose}</span>)}
    </span>
  )
}

/** Setup's first screen: nothing but the choice of language, until Continue. */
export default function FirstLanguage({ done }: { done: () => void }) {
  const now = useLanguage()
  const heading = useId()
  const go = useRef<HTMLDivElement>(null)
  useTitle(t('Choose your language'))
  // The likely language is chosen already, and Continue has the focus: one press and on. Choosing another draws the
  // page again, and Continue has the focus again, in that language.
  const toContinue = () => go.current?.querySelector<HTMLButtonElement>(':scope > .btn')?.focus({ preventScroll: true })
  useEffect(() => { const timer = window.setTimeout(toContinue, 0); return () => window.clearTimeout(timer) }, [])
  // Not id="main": setup puts the focus on a step's heading, which must not take it from Continue.
  return (
    <main className="lang-first" aria-labelledby={heading}>
      <header>
        <IconGlobe size={56} className="lang-first-globe" aria-hidden="true" />
        <h1 id={heading}><span className="sr-only">{t('Choose your language')}</span><Turning now={now} /></h1>
      </header>
      <Chooser choose={(code) => { if (code === now) toContinue(); else void chooseLanguage(code) }} />
      <div className="lang-first-go" ref={go}>
        <Suspense fallback={null}><RegionLine /></Suspense>
        <Button variant="primary" size="big" aria-describedby={heading} onClick={() => { void chooseLanguage(now); done() }}>{t('Continue')}</Button>
      </div>
    </main>
  )
}
