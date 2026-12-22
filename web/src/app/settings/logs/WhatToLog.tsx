// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { t, tn, tx } from '../../../i18n'
import { IconShield } from '../../../icons'
import { Button } from '../../../ui/Button'
import { Select, Switch } from '../../../ui/Field'
import { toast } from '../../../ui/Toast'
import { changeLogSettings, type LogSettings, type LogSettingsChange } from '../../api/client.generated'
import { useSession } from '../../session'
import { Row, Section } from '../../ui/parts'
import { why } from '../../words'
import { LEVELS } from './shared'

// Each area's level takes effect at once, with no restart.
export function WhatToLog({ view, onView }: { view: LogSettings; onView: (v: LogSettings) => void }) {
  const { http } = useSession()
  const [busy, setBusy] = useState('')
  const [minutes, setMinutes] = useState(30)
  const change = async (what: string, body: LogSettingsChange, said?: string) => {
    setBusy(what)
    try {
      onView(await changeLogSettings(http, body))
      if (said) toast(said)
    } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy('') }
  }
  const levels = new Map(view.levels.map((l) => [l.area, l.level]))
  return (
    <>
      <div className="lg-privacy" role="note">
        <IconShield />
        <p><b>{t('Your logs stay with you.')}</b> {t('They are written only to this server’s own disk. They are never uploaded, and nobody, including the people who make this software, sees them unless you choose to send a file yourself.')}</p>
      </div>
      <Section title={t('Catch a problem')} desc={t('Records everything for a while, in every area and module, including the titles of what is played. Then try to make the problem happen. It stops by itself, and your settings below aren’t changed.')}>
        <Row label={t('How long')}>
          <Select aria-label={t('How long')} value={String(minutes)} disabled={!!view.recordingUntil} onChange={(e) => setMinutes(Number(e.target.value))}
            options={[10, 30, 60, 120].map((m) => ({ value: String(m), label: m < 60 ? tn('{count} minute', '{count} minutes', m) : tn('{count} hour', '{count} hours', m / 60) }))} />
          <Button variant="primary" busy={busy === 'record'} disabled={!!view.recordingUntil} onClick={() => void change('record', { recordMinutes: minutes }, t('Recording everything'))}>{view.recordingUntil ? t('Recording…') : t('Record everything')}</Button>
        </Row>
      </Section>
      <Section title={t('Keep the last minutes')} desc={t('Kept in memory only, and written down when the server stops answering, when part of it crashes, or when you press Save what just happened. Nothing is written otherwise.')}>
        <Row label={t('The last 10 minutes, in full detail')} desc={t('Everything every area and module says, whatever its level below, including the titles of what is played. Up to 16 MB of memory.')}>
          <Switch checked={view.flight} disabled={busy === 'flight'} label={t('Keep the last 10 minutes')} onChange={(flight) => void change('flight', { flight })} />
        </Row>
        <Row label={t('What the program was doing')} desc={t('Which parts of the server were busy in the last seconds, for a developer to read. It holds places in the program and timings, nothing of yours, and costs a little speed.')}>
          <Switch checked={view.trace} disabled={busy === 'trace'} label={t('Keep an execution trace')} onChange={(trace) => void change('trace', { trace })} />
        </Row>
      </Section>
      <Section title={t('What to log')} desc={t('How much each part of the server writes down. Changes work straight away, with no restart. Off still records crashes. Modules can have a level of their own, under Modules.')}>
        {view.categories.map((c) => {
          const fixed = view.fixed.includes(c.id)
          return (
            <Row key={c.id} label={tx(c.label)} desc={fixed ? <>{tx(c.description)} {t('Set when the server was started, until its next start.')}</> : tx(c.description)}>
              <Select aria-label={tx(c.label)} value={levels.get(c.id) || c.default} disabled={busy === c.id || fixed}
                onChange={(e) => void change(c.id, { levels: [{ area: c.id, level: e.target.value }] }, t('{area}: {level}', { area: tx(c.label), level: tx(LEVELS.find((l) => l.value === e.target.value)?.label) }))}
                options={LEVELS.map((l) => ({ value: l.value, label: l.value === c.default ? t('{level} (default)', { level: tx(l.label) }) : tx(l.label) }))} />
            </Row>
          )
        })}
      </Section>
    </>
  )
}
