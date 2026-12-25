// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// virtual:languages, for the first screen and the globe: every offered language under its own name, how much of the
// app is in it, and the few words it says for itself before its catalogue is loaded. All of it is worked out from the
// message files as the app is built, so a note like "partly in English" goes away by itself when the words are done.
import { catalogues, missingIn, sourceKeys } from './i18n-sources.mjs'
import { LANGUAGES, UI_LANGUAGES, trackLanguage } from '../src/languages.ts'

const ID = 'virtual:languages'
const capital = (text, code) => text.charAt(0).toLocaleUpperCase(code) + text.slice(1)
const nameIn = (at, code) => new Intl.DisplayNames([at], { type: 'language' }).of(code)

export async function languageFacts() {
  const [keys, all] = await Promise.all([sourceKeys(), catalogues()])
  const by = Object.fromEntries(all)
  return Object.fromEntries(UI_LANGUAGES.map((code) => {
    const cat = by[code] ?? {}
    const said = (key) => (code === 'en' ? key : typeof cat[key] === 'string' ? cat[key] : key)
    const done = code === 'en' ? 100 : Math.floor((100 * (keys.length - missingIn(cat, keys).length)) / keys.length)
    const english = LANGUAGES.find(([c]) => c === trackLanguage(code))[1] + (code === 'pt-BR' ? ' (Brazil)' : code === 'pt-PT' ? ' (Portugal)' : '')
    return [code, { own: capital(nameIn(code, code), code), english, done, partly: said('partly in English'), choose: said('Choose your language'), word: said('Language') }]
  }))
}

export function languages() {
  let facts
  return {
    name: 'languages',
    resolveId: (id) => (id === ID ? '\0' + ID : undefined),
    async load(id) {
      if (id !== '\0' + ID) return
      facts ??= languageFacts()
      return `export default ${JSON.stringify(await facts)}`
    },
  }
}
