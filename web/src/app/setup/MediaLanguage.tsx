// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState } from 'react'
import { languageNameHere, t, useLanguage, useRegion } from '../../i18n'
import { LANGUAGES, trackLanguage, UI_LANGUAGES } from '../../languages'
import { Select } from '../../ui/Field'
import { toast } from '../../ui/Toast'
import { changeSettings, getRatings, getSettings, type SettingsChange } from '../api/client.generated'
import { regionName } from '../edit/regions'
import { useReload } from '../forms'
import { useSession } from '../session'
import { Row, Section } from '../ui/parts'
import { why } from '../words'

// The suggestion is made once; what someone then chooses stays.
const DONE = 'wms.setup.mediaLanguage'
const suggested = () => { try { return localStorage.getItem(DONE) === '1' } catch { return false } }
const remember = () => { try { localStorage.setItem(DONE, '1') } catch { /* storage off */ } }

/**
 * Setup, once there is an account: the sound, subtitle, disc menu and description language and the age ratings' country, suggested
 * from the language and region chosen, each changeable here. Only what was never chosen is filled in.
 */
export default function MediaLanguage() {
  const { http } = useSession()
  const language = useLanguage()
  const { region } = useRegion()
  const { value, set } = useReload(() => getSettings(http))
  const ratings = useReload(() => getRatings(http))
  const [busy, setBusy] = useState(false)
  const save = async (change: SettingsChange) => {
    setBusy(true)
    try { set(await changeSettings(http, change)) } catch (e) { toast(why(e), { tone: 'danger' }) }
    setBusy(false)
  }
  const countries = ratings.value?.countries
  useEffect(() => {
    if (!value || !countries || suggested()) return
    remember()
    const code = trackLanguage(language)
    const known = LANGUAGES.some(([c]) => c === code)
    const change: SettingsChange = {}
    const untouched = !value.playback.audioLanguage && !value.playback.subtitleLanguage
    if (known && untouched) change.playback = { audioLanguage: code, subtitleLanguage: code }
    if (known && (value.values.menuLanguage ?? 'en') === 'en' && code !== 'en') change.values = { menuLanguage: code }
    // Posters and descriptions in the language chosen on the first screen.
    if (!value.values.metadataLanguage && language) change.values = { ...change.values, metadataLanguage: language }
    if (value.ratingCountry === 'US' && region !== 'US' && countries.some((c) => c.code === region)) change.ratingCountry = region
    if (Object.keys(change).length) void save(change)
  }, [value, countries])
  if (!value) return null
  const menu = typeof value.values.menuLanguage === 'string' ? value.values.menuLanguage : ''
  const described = typeof value.values.metadataLanguage === 'string' ? value.values.metadataLanguage : ''
  const languages = (none: string, now: string) => [{ value: '', label: none },
    ...[...new Set([...LANGUAGES.map(([c]) => c), ...(now ? [now] : [])])].map((c) => ({ value: c, label: languageNameHere(c) }))]
  const pick = (label: string, now: string, none: string, change: (v: string) => SettingsChange) => (
    <Row label={label}>
      <Select aria-label={label} disabled={busy} value={now} onChange={(e) => void save(change(e.target.value))} options={languages(none, now)} />
    </Row>
  )
  return (
    <Section title={t('Language of what you play')} desc={t('Suggested from your language. Change any of them.')}>
      {pick(t('Sound language'), value.playback.audioLanguage, t('The original language'), (v) => ({ playback: { audioLanguage: v } }))}
      {pick(t('Subtitle language'), value.playback.subtitleLanguage, t('Show none'), (v) => ({ playback: { subtitleLanguage: v } }))}
      {pick(t('Disc menus'), menu, t('The disc’s own first language'), (v) => ({ values: { menuLanguage: v } }))}
      <Row label={t('Posters and descriptions')}>
        <Select aria-label={t('Posters and descriptions')} disabled={busy} value={described} onChange={(e) => void save({ values: { metadataLanguage: e.target.value } })}
          options={[{ value: '', label: t('The server’s language') }, ...[...new Set([...UI_LANGUAGES, ...(described ? [described] : [])])].map((c) => ({ value: c, label: languageNameHere(c) }))]} />
      </Row>
      {countries && (
        <Row label={t('Age ratings')} desc={t('Whose age ratings titles are given, and how letters such as M are read. Age limits go by them.')}>
          <Select aria-label={t('Country')} disabled={busy} value={value.ratingCountry} onChange={(e) => void save({ ratingCountry: e.target.value })}
            options={countries.map((c) => ({ value: c.code, label: regionName(c.code, language) })).sort((a, b) => a.label.localeCompare(b.label, language))} />
        </Row>
      )}
    </Section>
  )
}
