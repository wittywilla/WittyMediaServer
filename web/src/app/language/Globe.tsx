// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { lazy, Suspense, useEffect, useRef, useState } from 'react'
import { chooseLanguage, nativeName, t, useLanguage } from '../../i18n'
import { IconGlobe } from '../../icons'
import './globe.css'

const Picker = lazy(() => import('./Picker'))

// The globe that was used to change the language, so it has the focus again once the app is drawn in the new one.
let back = false

export default function Globe({ inline }: { inline?: boolean }) {
  const now = useLanguage()
  const [open, setOpen] = useState(false)
  const button = useRef<HTMLButtonElement>(null)
  useEffect(() => {
    if (!back) return
    const timer = window.setTimeout(() => { back = false; button.current?.focus() }, 50)
    return () => window.clearTimeout(timer)
  }, [])
  const own = nativeName(now)
  const name = own.charAt(0).toLocaleUpperCase(now) + own.slice(1)
  const choose = (code: string) => {
    setOpen(false)
    if (code === now) return
    back = true
    void chooseLanguage(code)
  }
  return (
    <>
      <button ref={button} type="button" className={'lang-globe' + (inline ? ' inline' : '')} aria-haspopup="dialog" aria-label={t('Language: {language}', { language: name })} onClick={() => setOpen(true)}>
        <IconGlobe size={18} aria-hidden="true" />
        <span lang={now} dir="auto">{name}</span>
      </button>
      {open && <Suspense fallback={null}><Picker choose={choose} close={() => setOpen(false)} /></Suspense>}
    </>
  )
}
