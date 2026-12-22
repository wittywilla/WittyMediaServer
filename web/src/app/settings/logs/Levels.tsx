// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { t, tn, tx } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { Select, Switch } from '../../../ui/Field'
import { Row, Section } from '../../ui/parts'
import type { Page } from './Logs'
import { AMOUNTS, amountName } from './words'

const MINUTES = [10, 30, 60, 120, 240]

// How much each area writes down, a recording of everything for a while, and what is kept in memory for when something
// goes wrong. Each change is saved as it is made and works at once.
export function Levels({ view, change, busy }: Page) {
  const [minutes, setMinutes] = useState('30')
  const recording = !!view.recordingUntil
  const now = new Map(view.levels.map((l) => [l.area, l.level]))
  return (
    <>
      <Section title={t('Catch a problem')} desc={t('Records everything for a while, in every area and module, including the titles of what is played. Then try to make the problem happen. It stops by itself, and your settings below aren’t changed.')}>
        <Row label={t('How long')}>
          <Select aria-label={t('How long to record')} value={minutes} disabled={recording} onChange={(e) => setMinutes(e.target.value)}
            options={MINUTES.map((m) => ({ value: String(m), label: m < 60 ? tn('{count} minute', '{count} minutes', m) : tn('{count} hour', '{count} hours', m / 60) }))} />
          <Button variant="primary" busy={busy} disabled={recording} onClick={() => void change({ recordMinutes: Number(minutes) }, t('Recording everything'))}>{recording ? t('Recording…') : t('Record everything')}</Button>
        </Row>
      </Section>
      <Section title={t('Keep the last minutes')} desc={t('Kept in memory only, and written down when part of the server crashes or when you press Save what just happened.')}>
        <Row label={t('The last minutes, in full detail')} desc={t('Everything every area and module says, whatever its level below, including the titles of what is played.')}>
          <Switch label={t('Keep the last minutes in full detail')} checked={view.flight} disabled={busy} onChange={(on) => void change({ flight: on }, t('Saved'))} />
        </Row>
        <Row label={t('What the program was doing')} desc={t('A trace of the last seconds, for a developer. It holds places in the program and timings, nothing of yours, and costs a little speed.')}>
          <Switch label={t('Keep a trace of what the program was doing')} checked={view.trace} disabled={busy} onChange={(on) => void change({ trace: on }, t('Saved'))} />
        </Row>
      </Section>
      <Section title={t('What to log')} desc={t('How much each part of the server writes down. Changes work straight away, with no restart. Off still records crashes. Modules can have a level of their own, under Modules.')}>
        {view.categories.map((c) => {
          const fixed = view.fixed.includes(c.id)
          return (
            <Row key={c.id} label={tx(c.label)} desc={<>{tx(c.description)}{fixed && <> {t('Set when the server was started, so it stays as it is until the next start.')}</>}</>}>
              <Select value={now.get(c.id) ?? c.default} disabled={fixed}
                options={AMOUNTS.map((l) => ({ value: l, label: l === c.default ? t('{level} (default)', { level: amountName(l) }) : amountName(l) }))}
                onChange={(e) => void change({ levels: [{ area: c.id, level: e.target.value }] }, t('{area}: {level}', { area: tx(c.label), level: amountName(e.target.value) }))} />
            </Row>
          )
        })}
      </Section>
    </>
  )
}
