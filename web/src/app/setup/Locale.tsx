// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { languageLabel, languageNameHere, t } from '../../i18n'
import { UI_LANGUAGES } from '../../languages'
import { Select } from '../../ui/Field'
import { toast } from '../../ui/Toast'
import { changeSettings, getSettings, type SettingsChange } from '../api/client.generated'
import { useReload } from '../forms'
import { useSession } from '../session'
import { LanguageSelect } from '../settings/Language'
import { LoadFailed, Row, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import type { StepProps } from './more'

/**
 * The language of these pages, the sound and disc menu language, and the time zone. Before there is an account only the
 * first can be kept; the rest are asked again with the server's settings, so they are shown once someone is signed in.
 */
export function LocaleStep({ head, actions }: StepProps) {
  const { me } = useSession()
  return (
    <section className="su-narrow">
      {head}
      <Section>
        <Row label={t('Language of these pages')}><LanguageSelect /></Row>
      </Section>
      {me && <ServerLocale />}
      {actions}
    </section>
  )
}

export function ServerLocale() {
  const { http } = useSession()
  const { value, set, failed, reload } = useReload(() => getSettings(http))
  const [busy, setBusy] = useState(false)
  if (!value) return failed ? <LoadFailed what={t('Settings')} why={why(failed)} retry={reload} /> : <Spinner />
  const save = async (change: SettingsChange) => {
    setBusy(true)
    try { set(await changeSettings(http, change)) } catch (e) { toast(why(e), { tone: 'danger' }) }
    setBusy(false)
  }
  const word = (key: string) => (typeof value.values[key] === 'string' ? (value.values[key] as string) : '')
  const languages = (none: string, now: string) => [{ value: '', label: none }, ...[...new Set([...UI_LANGUAGES, ...(now ? [now] : [])])].map((c) => ({ value: c, label: languageLabel(c, languageNameHere(c)) }))]
  const zones = (Intl as unknown as { supportedValuesOf?: (of: string) => string[] }).supportedValuesOf?.('timeZone') ?? []
  const zone = word('timeZone')
  return (
    <Section>
      <Row label={t('Sound language')} desc={t('Which sound plays first for someone who hasn’t chosen.')}>
        <Select aria-label={t('Sound language')} disabled={busy} value={value.playback.audioLanguage} onChange={(e) => void save({ playback: { audioLanguage: e.target.value } })} options={languages(t('The original language'), value.playback.audioLanguage)} />
      </Row>
      <Row label={t('Disc menus')}>
        <Select aria-label={t('Disc menus')} disabled={busy} value={word('menuLanguage')} onChange={(e) => void save({ values: { menuLanguage: e.target.value } })} options={languages(t('The disc’s own first language'), word('menuLanguage'))} />
      </Row>
      <Row label={t('Time zone')} desc={t('This computer’s is {zone}.', { zone: value.timeZoneComputer })}>
        <Select aria-label={t('Time zone')} disabled={busy} value={zone} onChange={(e) => void save({ values: { timeZone: e.target.value } })}
          options={[{ value: '', label: t('The computer’s own') }, ...[...new Set([...zones, ...(zone ? [zone] : [])])].map((z) => ({ value: z, label: z }))]} />
      </Row>
    </Section>
  )
}
