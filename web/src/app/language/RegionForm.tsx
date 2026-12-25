// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useContext, useEffect, useState } from 'react'
import { t, useLanguage, useRegion } from '../../i18n'
import { calendar, date, deviceRegion, MARKS, number, readChoice, regionChoice, resolve, weekdayName, type RegionChoice, type Resolved } from '../../i18n/formats'
import { Field, Select, Switch } from '../../ui/Field'
import { toast } from '../../ui/Toast'
import { regionName } from '../edit/regions'
import { SessionContext } from '../session'
import { why } from '../words'
import { chooseRegion } from './kept'
import './region.css'

const COUNTRIES = ['AE', 'AR', 'AT', 'AU', 'BE', 'BG', 'BR', 'CA', 'CH', 'CL', 'CN', 'CO', 'CZ', 'DE', 'DK', 'DZ', 'EE', 'EG', 'ES', 'FI', 'FR', 'GB', 'GR', 'HK', 'HR', 'HU', 'ID', 'IE', 'IL', 'IN', 'IQ', 'IS', 'IT', 'JO', 'JP', 'KR', 'KW', 'LB', 'LT', 'LU', 'LV', 'MA', 'MX', 'MY', 'NG', 'NL', 'NO', 'NZ', 'PE', 'PH', 'PK', 'PL', 'PT', 'QA', 'RO', 'RS', 'RU', 'SA', 'SE', 'SG', 'SI', 'SK', 'TH', 'TN', 'TR', 'TW', 'UA', 'US', 'UY', 'VE', 'VN', 'ZA']

const zones = (): string[] => {
  try { return (Intl as unknown as { supportedValuesOf: (k: string) => string[] }).supportedValuesOf('timeZone') } catch { return [] }
}

// Now, again each half minute, so the example is the real time.
function useNow() {
  const [now, set] = useState(() => new Date())
  useEffect(() => { const id = window.setInterval(() => set(new Date()), 30_000); return () => window.clearInterval(id) }, [])
  return now
}

/** "Friday, December 25 · 4:42 PM · week starts Sunday", as things are written now. */
export function RegionExample({ of }: { of?: Resolved }) {
  const mine = useRegion()
  const r = of ?? mine
  const now = useNow()
  const day = r.date
    ? `${date(now, { weekday: 'long' }, r)} ${date(now, { dateStyle: 'medium' }, r)}`
    : date(now, { weekday: 'long', month: 'long', day: 'numeric' }, r)
  return (
    <span className="region-example">
      <bdi>{day}</bdi> · <bdi>{date(now, { hour: 'numeric', minute: '2-digit' }, r)}</bdi> · <bdi>{t('week starts {day}', { day: weekdayName(r.weekStart, 'long', r) })}</bdi>
    </span>
  )
}

/** The person whose choice is changed, if anyone is signed in (setup's first screen comes before). */
function useWho() {
  const session = useContext(SessionContext)
  return session?.me ? { http: session.http, id: session.me.id } : undefined
}

/**
 * "Match this device", and under it, when it's off, every choice of its own. Each option is its own example. With
 * `house` it edits that choice (the server's usual one) instead of the person's own.
 */
export function RegionForm({ house }: { house?: { value: RegionChoice; change: (next: RegionChoice) => void } }) {
  const language = useLanguage()
  useRegion()
  const who = useWho()
  const now = useNow()
  const choice = house?.value ?? regionChoice()
  const device = deviceRegion()
  const save = (change: Partial<RegionChoice>) => {
    if (house) return house.change(readChoice({ ...choice, ...change }))
    void chooseRegion(readChoice({ ...choice, ...change }), who).catch((e) => toast(why(e), { tone: 'danger' }))
  }
  // What each option would write, with the rest as they are.
  const with_ = (change: Partial<RegionChoice>): Resolved => resolve({ ...choice, ...change }, language, device)
  // What "from the region" stands for.
  const usual = (change: Partial<RegionChoice>) => t('As in the region ({example})', { example: change.date !== undefined ? date(now, { dateStyle: 'medium' }, with_(change)) : change.hours !== undefined ? date(now, { hour: 'numeric', minute: '2-digit' }, with_(change)) : change.weekStart !== undefined ? weekdayName(with_(change).weekStart) : sample(with_(change)) })
  const sample = (r: Resolved) => number(1234567.89, r.locale, undefined, r)
  const gb = 1234567.89
  const afternoon = new Date(now.getFullYear(), now.getMonth(), now.getDate(), 16, 42)
  const own = resolve({ ...choice, match: false }, language, device)
  const countries = COUNTRIES.includes(own.region) ? COUNTRIES : [...COUNTRIES, own.region]
  const allZones = [...new Set([...zones(), ...(choice.timeZone ? [choice.timeZone] : [])])].sort()
  return (
    <div className="region-form">
      <div className="region-match">
        <span><b>{t('Match this device')}</b><RegionExample of={house && resolve(choice, language, device)} /></span>
        <Switch label={t('Match this device')} checked={choice.match} onChange={(match) => save(match ? { match } : { match, region: own.region })} />
      </div>
      {!choice.match && (
        <div className="region-fields">
          <Field label={t('Region')}>
            <Select value={own.region} onChange={(e) => save({ region: e.target.value })}
              options={countries.map((c) => ({ value: c, label: regionName(c, language) })).sort((a, b) => a.label.localeCompare(b.label, language))} />
          </Field>
          <Field label={t('Date style')}>
            <Select value={choice.date} onChange={(e) => save({ date: e.target.value as RegionChoice['date'] })}
              options={[{ value: '', label: usual({ date: '' }) }, ...(['short', 'medium', 'long', 'iso'] as const).map((d) => ({ value: d, label: date(now, { dateStyle: 'medium' }, with_({ date: d })) }))]} />
          </Field>
          <Field label={t('Clock')}>
            <Select value={choice.hours} onChange={(e) => save({ hours: e.target.value as RegionChoice['hours'] })}
              options={[{ value: '', label: usual({ hours: '' }) }, { value: '12', label: t('12-hour ({example})', { example: calendar(afternoon, { hour: 'numeric', minute: '2-digit' }, with_({ hours: '12' })) }) }, { value: '24', label: t('24-hour ({example})', { example: calendar(afternoon, { hour: 'numeric', minute: '2-digit' }, with_({ hours: '24' })) }) }]} />
          </Field>
          <Field label={t('First day of the week')}>
            <Select value={String(choice.weekStart)} onChange={(e) => save({ weekStart: Number(e.target.value) })}
              options={[{ value: '0', label: usual({ weekStart: 0 }) }, ...[1, 6, 7].map((d) => ({ value: String(d), label: weekdayName(d) }))]} />
          </Field>
          <Field label={t('Numbers')}>
            <Select value={choice.numbers} onChange={(e) => save({ numbers: e.target.value as RegionChoice['numbers'] })}
              options={[{ value: '', label: usual({ numbers: '' }) }, ...(Object.keys(MARKS) as (keyof typeof MARKS)[]).map((k) => ({ value: k, label: sample(with_({ numbers: k })) }))]} />
          </Field>
          <Field label={t('File sizes')}>
            <Select value={choice.size || 'decimal'} onChange={(e) => save({ size: e.target.value as RegionChoice['size'] })}
              options={[{ value: 'decimal', label: t('{size} GB', { size: number(gb / 1e6, own.locale, { maximumFractionDigits: 2 }, own) }) + ' (1000)' }, { value: 'binary', label: t('{size} GiB', { size: number(gb / 1024 ** 2, own.locale, { maximumFractionDigits: 2 }, own) }) + ' (1024)' }]} />
          </Field>
          <Field label={t('Time zone')}>
            <Select value={choice.timeZone} onChange={(e) => save({ timeZone: e.target.value })}
              options={[{ value: '', label: t('This device’s ({zone})', { zone: device.timeZone.replace(/_/g, ' ') }) }, ...allZones.map((z) => ({ value: z, label: z.replace(/_/g, ' ') }))]} />
          </Field>
        </div>
      )}
    </div>
  )
}
