// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { language, languageLabel, languageNameHere, nativeName, setLanguage, t, useLanguage } from '../../i18n'
import { LANGUAGES, UI_LANGUAGES } from '../../languages'
import { Select } from '../../ui/Field'
import { toast } from '../../ui/Toast'
import { changeSettings, getSettings, type SettingsChange } from '../api/client.generated'
import { useReload } from '../forms'
import { useSession } from '../session'
import { LoadFailed, PageHead, Row, Section, Spinner } from '../ui/parts'
import { why } from '../words'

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
      options={UI_LANGUAGES.map((c) => ({ value: c, label: languageLabel(c, c === now ? nativeName(c) : `${nativeName(c)} (${languageNameHere(c)})`) }))} />
  )
}

const zones = (): string[] => {
  try { return (Intl as unknown as { supportedValuesOf: (k: string) => string[] }).supportedValuesOf('timeZone') } catch { return [] }
}

// What the whole server goes by, which only an administrator chooses.
function ForEveryone() {
  const { http } = useSession()
  const { value, failed, reload, set } = useReload(() => getSettings(http))
  const [busy, setBusy] = useState(false)
  if (!value) return failed ? <LoadFailed what={t('Settings')} why={why(failed)} retry={reload} /> : <Spinner />
  const save = async (change: SettingsChange) => {
    setBusy(true)
    try { set(await changeSettings(http, change)); toast(t('Saved')) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  // A server that doesn't name the setting doesn't keep one.
  const hasZone = Object.hasOwn(value.values, 'timeZone')
  const zone = String(value.values.timeZone ?? '')
  const own = value.timeZoneComputer
  const all = [...new Set([...zones(), ...(zone ? [zone] : [])])].sort()
  return (
    <Section title={t('For everyone on this server')}>
      <Row label={t('Sound language')} desc={t('The sound track a movie or show starts with, for whoever hasn’t chosen one, when it has one in this language.')}>
        <Select aria-label={t('Sound language')} value={value.playback.audioLanguage} disabled={busy} onChange={(e) => void save({ playback: { audioLanguage: e.target.value } })}
          options={[{ value: '', label: t('The original language') }, ...LANGUAGES.map(([code]) => ({ value: code, label: languageNameHere(code) }))]} />
      </Row>
      {hasZone && <Row label={t('Time zone')} desc={t('Guide days, schedules, recordings and the logs follow this.')}>
        <Select aria-label={t('Time zone')} value={zone} disabled={busy} onChange={(e) => void save({ values: { timeZone: e.target.value } })}
          options={[{ value: '', label: own ? t('The computer’s own ({zone})', { zone: own }) : t('The computer’s own') }, ...all.map((z) => ({ value: z, label: z.replace(/_/g, ' ') }))]} />
      </Row>}
    </Section>
  )
}

export function Language() {
  const { me } = useSession()
  return (
    <>
      <PageHead title={t('Language')} />
      <Section>
        <Row label={t('Language of these pages')} desc={t('The words of the app, on this device. Movies, shows and their details keep their own languages.')}>
          <LanguageSelect />
        </Row>
      </Section>
      {me?.role === 'admin' && <ForEveryone />}
    </>
  )
}
