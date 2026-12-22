// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useId } from 'react'
import { t } from '../../../i18n'
import './server.css'

const PROFILES = () => [
  { id: 'speed', name: t('Speed'), text: t('Starts and seeks fastest, with a slightly softer picture.'), hw: t('Small and low-power computers, storage boxes, laptops on battery, several viewers at once.') },
  { id: 'balanced', name: t('Balanced'), text: t('A good balance of picture and speed. The default.'), hw: t('Any desktop or laptop from the last 8 years or so, or any working hardware encoder.') },
  { id: 'quality', name: t('Quality'), text: t('A noticeably sharper picture, using about three times the processor work of Balanced.'), hw: t('Processors with 6 or more cores, or a hardware encoder.') },
]

export function QualityProfiles({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  const name = useId()
  return (
    <div className="srv-cards" role="radiogroup" aria-label={t('Quality profile')}>
      {PROFILES().map((p) => (
        <label key={p.id} className={'srv-card' + (value === p.id ? ' on' : '')}>
          <input type="radio" name={name} checked={value === p.id} onChange={() => onChange(p.id)} />
          <span><b>{p.name}</b><span className="srv-muted">{t('{text} Best for: {hardware}', { text: p.text, hardware: p.hw })}</span></span>
        </label>
      ))}
    </div>
  )
}
