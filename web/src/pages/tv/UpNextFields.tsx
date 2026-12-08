// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { Switch } from '../../ui'
import { t, tk } from '../../i18n'
import type { UpNext, UpNextBanner } from './tvApi'
import './tveditor.css'

// "Coming up next" (docs/CHANNELS.md): the "Up next" banner over a programme, and the What's next screen before the
// next. The same fields for one channel (the channel editor's bumpers) and for the server's default (TV settings).

// What a server starts with, as channels.DefaultUpNext.
export const DEFAULT_UP_NEXT: UpNext = { banner: 'end', bannerSec: 10, screen: true, screenSec: 10, squeeze: true }

const BANNERS: { v: UpNextBanner; label: string; hint: string }[] = [
  { v: 'end', label: tk('Near the end'), hint: tk('As the credits start') },
  { v: 'middle', label: tk('Halfway through'), hint: tk('Once, in the middle') },
  { v: 'both', label: tk('Both'), hint: tk('Halfway, and near the end') },
  { v: 'off', label: tk('Never'), hint: tk('No banner') },
]
const SECONDS = [5, 8, 10, 15, 20, 30]

// The setting as the server keeps it: the TV settings' tvUpNext, "" for the default.
export function parseUpNext(v: string | undefined): UpNext {
  if (!v) return DEFAULT_UP_NEXT
  try { return { ...DEFAULT_UP_NEXT, ...JSON.parse(v) } } catch { return DEFAULT_UP_NEXT }
}

// In a sentence, for a channel that follows the server's.
export function describeUpNext(u: UpNext): string {
  const banner = u.banner === 'off' ? t('No "Up next" banner') : t('"Up next" banner {when}, for {n} s', { when: t(BANNERS.find((b) => b.v === u.banner)?.label || '').toLowerCase(), n: u.bannerSec || 10 })
  return banner + '. ' + (u.squeeze ? t('End credits squeezed into a box.') + ' ' : '') + (u.screen ? t("What's next screen for {n} s before each programme.", { n: u.screenSec || 10 }) : t("No What's next screen."))
}

export function UpNextFields({ value, onChange, name }: { value: UpNext; onChange: (u: UpNext) => void; name: string }) {
  const set = (p: Partial<UpNext>) => onChange({ ...value, ...p })
  return (
    <div className="tve-trim">
      <fieldset className="tve-radios row">
        <legend>{t('"Up next" banner along the bottom of the picture')}</legend>
        {BANNERS.map((o) => (
          <label key={o.v} className={'tve-radio' + (value.banner === o.v ? ' on' : '')}>
            <input type="radio" name={name + '-banner'} checked={value.banner === o.v} onChange={() => set({ banner: o.v })} />
            <span><b>{t(o.label)}</b><small>{t(o.hint)}</small></span>
          </label>
        ))}
      </fieldset>
      {value.banner !== 'off' && (
        <div className="tvs-three">
          <label>{t('The banner stays up for')}
            <select className="select" value={value.bannerSec || 10} onChange={(e) => set({ bannerSec: Number(e.target.value) })}>
              {SECONDS.map((n) => <option key={n} value={n}>{t('{n} seconds', { n })}</option>)}
            </select>
          </label>
        </div>
      )}
      <div className="tve-trim-switch">
        <Switch checked={!!value.squeeze} label={t('Squeeze the end credits into a box')} onChange={(v) => set({ squeeze: v })} />
        <div><b>{t('Squeeze the end credits into a box')}</b><span>{t("While a programme's end credits roll, they shrink into a box and the rest of the screen says what's on next. Only where the credits are known: from the file's chapters or markers, or found by listening to the season after a scan.")}</span></div>
      </div>
      <div className="tve-trim-switch">
        <Switch checked={value.screen} label={t("What's next screen between programmes")} onChange={(v) => set({ screen: v })} />
        <div><b>{t("What's next screen between programmes")}</b><span>{t('After the commercials, before the next programme: what it is and when it starts, and what follows it. Part of the schedule, so every app shows it and the timetable holds.')}</span></div>
      </div>
      {value.screen && (
        <div className="tvs-three">
          <label>{t('The screen plays for')}
            <select className="select" value={value.screenSec || 10} onChange={(e) => set({ screenSec: Number(e.target.value) })}>
              {SECONDS.map((n) => <option key={n} value={n}>{t('{n} seconds', { n })}</option>)}
            </select>
          </label>
        </div>
      )}
    </div>
  )
}
