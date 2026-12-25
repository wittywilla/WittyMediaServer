// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useId, useState } from 'react'
import LANGS from 'virtual:languages'
import { languageNameHere, t, tk, useLanguage } from '../../i18n'
import { IconCheck, IconSearch } from '../../icons'
import { deviceLanguages, UI_LANGUAGES } from '../../languages'
import { plain } from '../settings/search'
import './chooser.css'

// Said by each language for itself, from its own catalogue (virtual:languages): named here so they count as messages.
tk('partly in English')
tk('Choose your language')

// Under this much of the app in a language, its button says that English shows through.
const FAR_FROM_COMPLETE = 95

const byName = (a: string, b: string) => LANGS[a].own.localeCompare(LANGS[b].own, 'en')

/** Every language the app is offered in, as big buttons under its own name: the device's first, with a search. */
export function Chooser({ choose }: { choose: (code: string) => void }) {
  const now = useLanguage()
  const [query, setQuery] = useState('')
  const id = useId()
  const words = plain(query).split(/\s+/).filter(Boolean)
  const found = (code: string) => {
    const text = plain(`${LANGS[code].own} ${LANGS[code].english} ${languageNameHere(code)} ${code}`)
    return words.every((w) => text.includes(w))
  }
  const device = deviceLanguages()
  const mine = device.filter(found)
  const rest = UI_LANGUAGES.filter((c) => !device.includes(c)).sort(byName).filter(found)
  const group = (key: string, title: string, codes: string[]) => (codes.length ? (
    <section className="lang-group" aria-labelledby={id + key}>
      <h2 id={id + key}>{title}</h2>
      <ul role="list">
        {codes.map((code) => (
          <li key={code}>
            <button type="button" className="lang-choice" aria-pressed={code === now} onClick={() => choose(code)}>
              <span className="lang-own" lang={code} dir="auto">{LANGS[code].own}</span>
              {LANGS[code].done < FAR_FROM_COMPLETE && <span className="lang-partly" lang={code} dir="auto">{LANGS[code].partly}</span>}
              {code === now && <IconCheck size={18} className="lang-tick" aria-hidden="true" />}
            </button>
          </li>
        ))}
      </ul>
    </section>
  ) : null)
  return (
    <div className="lang-chooser">
      <div className="lang-search" role="search">
        <IconSearch size={18} aria-hidden="true" />
        <input type="search" aria-label={t('Search languages')} placeholder={t('Search languages')} value={query} onChange={(e) => setQuery(e.target.value)}
          autoComplete="off" spellCheck={false} onKeyDown={(e) => {
            if (e.key === 'Escape' && query) { e.preventDefault(); e.stopPropagation(); setQuery('') }
            // Enter takes the only one, or the first found.
            if (e.key === 'Enter' && words.length) { e.preventDefault(); const first = mine[0] ?? rest[0]; if (first) choose(first) }
          }} />
      </div>
      <p className="sr-only" role="status">{words.length && !mine.length && !rest.length ? t('No language found') : ''}</p>
      {words.length > 0 && !mine.length && !rest.length && <p className="lang-none muted">{t('No language found')}</p>}
      {group('device', t('Your device'), mine)}
      {group('rest', t('Other languages'), rest)}
    </div>
  )
}
