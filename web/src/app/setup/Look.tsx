// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { t } from '../../i18n'
import { useDevice } from '../../sdui/useDevice'
import { Select } from '../../ui/Field'
import { toast } from '../../ui/Toast'
import { chooseLook } from '../api/client.generated'
import { useLooks } from '../appearance/data'
import { ColoursCard } from '../appearance/ColoursCard'
import { paletteOf } from '../appearance/model.ts'
import { useSession } from '../session'
import { LoadFailed, Row, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import type { StepProps } from './more'
import '../appearance/appearance.css'

/** The look and theme everyone starts with, and the colours. The page takes them at once, as its own preview. */
export function LookStep({ head, actions }: StepProps) {
  const { http } = useSession()
  const device = useDevice()
  const { value, failed, reload } = useLooks(device.formFactor)
  const [busy, setBusy] = useState(false)
  if (!value) return <section className="su-narrow">{head}{failed ? <LoadFailed what={t('Appearance')} why={why(failed)} retry={reload} /> : <Spinner />}{actions}</section>
  const { looks, themes, theme } = value
  const chosen = looks.chosen.find((c) => c.for === 'everyone' && !c.formFactor)
  const look = chosen?.look || looks.looks.find((l) => l.allowed)?.id || ''
  const choose = async (next: { look: string; theme?: string }) => {
    setBusy(true)
    try { await chooseLook(http, { ...next, for: 'everyone' }); reload() } catch (e) { toast(why(e), { tone: 'danger' }) }
    setBusy(false)
  }
  return (
    <section className="su-narrow">
      {head}
      <Section>
        <Row label={t('Look')} desc={looks.looks.find((l) => l.id === look)?.tagline}>
          <Select aria-label={t('Look')} value={look} disabled={busy || !!looks.requiredLook} onChange={(e) => void choose({ look: e.target.value, ...(chosen?.theme ? { theme: chosen.theme } : {}) })}
            options={looks.looks.map((l) => ({ value: l.id, label: l.name, disabled: !l.allowed }))} />
        </Row>
        <Row label={t('Theme')}>
          <Select aria-label={t('Theme')} value={chosen?.theme ?? ''} disabled={busy || !look || !!looks.requiredTheme} onChange={(e) => void choose({ look, ...(e.target.value ? { theme: e.target.value } : {}) })}
            options={[{ value: '', label: t('The look’s own') }, ...themes.filter((x) => !x.own).map((x) => ({ value: x.id, label: x.name }))]} />
        </Row>
      </Section>
      <ColoursCard modules={Object.keys(theme.modules ?? {})} palette={paletteOf(theme.tokens)} admin />
      {actions}
    </section>
  )
}
