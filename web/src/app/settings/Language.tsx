// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { language, languageNameHere, nativeName, setLanguage, t, useLanguage } from '../../i18n'
import { UI_LANGUAGES } from '../../languages'
import { Select } from '../../ui/Field'
import { toast } from '../../ui/Toast'
import { PageHead, Row, Section } from '../ui/parts'

// The language of the app's own words, kept on this device: each person's phone or TV may be in another one. The pages
// the server draws are asked for in it too.
export function LanguageSelect() {
  const now = useLanguage()
  const [busy, setBusy] = useState(false)
  const choose = async (next: string) => {
    setBusy(true)
    await setLanguage(next)
    setBusy(false)
    // A language whose words couldn't be loaded stays as it was.
    if (language() === next) toast(t('The app is now in {language}', { language: nativeName(next) }))
  }
  return (
    <Select aria-label={t('Language of these pages')} value={now} disabled={busy} onChange={(e) => void choose(e.target.value)}
      options={UI_LANGUAGES.map((c) => ({ value: c, label: c === now ? nativeName(c) : `${nativeName(c)} (${languageNameHere(c)})` }))} />
  )
}

export function Language() {
  return (
    <>
      <PageHead title={t('Language')} />
      <Section>
        <Row label={t('Language of these pages')} desc={t('The words of the app, on this device. Films, shows and their details keep their own languages.')}>
          <LanguageSelect />
        </Row>
      </Section>
    </>
  )
}
