// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { Field, Input, Select } from '../../ui'
import { t, tn } from '../../i18n'
import './tveditor.css'

export type AdCounts = { between?: number; maxSeconds?: number; breakEveryMin?: number; breakAds?: number }

// How many commercials and where they fall: after each programme and in breaks inside it.
// The same fields set the default for new channels in WittyTV's settings.
export default function AdFields({ f, set }: { f: AdCounts; set: (p: AdCounts) => void }) {
  return (
    <div className="tve-adfields">
      <Field label={t('After each show, play')}>
        <Select value={f.between || 0} onChange={(e) => set({ between: Number(e.target.value) })}>
          {[0, 1, 2, 3, 4, 5].map((n) => <option key={n} value={n}>{n === 0 ? t('Only in gaps') : tn('{count} commercial', '{count} commercials', n)}</option>)}
        </Select>
      </Field>
      <Field label={t('During a programme, a break every')}>
        <Select value={f.breakEveryMin || 0} onChange={(e) => { const m = Number(e.target.value); set({ breakEveryMin: m, breakAds: m ? f.breakAds || 2 : 0 }) }}>
          {[0, 10, 15, 20, 30, 45, 60].map((m) => <option key={m} value={m}>{m === 0 ? t('No breaks') : tn('{count} minute', '{count} minutes', m)}</option>)}
        </Select>
      </Field>
      {!!f.breakEveryMin && (
        <Field label={t('Each break plays')}>
          <Select value={f.breakAds || 2} onChange={(e) => set({ breakAds: Number(e.target.value) })}>
            {[1, 2, 3, 4, 5].map((n) => <option key={n} value={n}>{tn('{count} commercial', '{count} commercials', n)}</option>)}
          </Select>
        </Field>
      )}
      <Field label={t('Longest commercial (seconds)')} hint={t('Empty for any length.')}>
        <Input type="number" inputMode="numeric" min={0} max={3600} value={f.maxSeconds || ''} onChange={(e) => set({ maxSeconds: Math.max(0, Number(e.target.value) || 0) })} />
      </Field>
      {!!f.breakEveryMin && <p className="hint tve-adfields-note">{t("No break comes so near the end that you'd just wait for the programme to finish. With “Cut commercials short” on, these give way too, once those after the programme have.")}</p>}
    </div>
  )
}
