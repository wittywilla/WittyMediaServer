// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { t } from '../../i18n'
import { useDevice } from '../../sdui/useDevice'
import { Segmented } from '../../ui/Choice'
import { Select } from '../../ui/Field'
import { LayoutThumb } from '../../ui/LayoutThumb'
import type { WireMap } from '../../ui/layoutSpecs'
import { toast } from '../../ui/Toast'
import { chooseLook } from '../api/client.generated'
import { useLooks, useWires } from '../appearance/data'
import { colorsOf } from '../appearance/shared'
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
  // The kind of device the pictures of the looks are drawn for; what is chosen holds on all of them.
  const [shownFor, setShownFor] = useState<string>(device.formFactor)
  const wires = useWires(value?.looks.looks.map((l) => l.id) ?? [])
  if (!value) return <section className="su-narrow">{head}{failed ? <LoadFailed what={t('Appearance')} why={why(failed)} retry={reload} /> : <Spinner />}{actions}</section>
  const { looks, themes, theme } = value
  const chosen = looks.chosen.find((c) => c.for === 'everyone' && !c.formFactor)
  const look = chosen?.look || looks.looks.find((l) => l.allowed)?.id || ''
  const colours = colorsOf(themes.find((x) => x.id === (chosen?.theme ?? theme.id)) ?? themes[0])
  const choose = async (next: { look: string; theme?: string }) => {
    setBusy(true)
    try { await chooseLook(http, { ...next, for: 'everyone' }); reload() } catch (e) { toast(why(e), { tone: 'danger' }) }
    setBusy(false)
  }
  return (
    <section className="su-narrow">
      {head}
      <Section title={t('Look')}>
        <Row label={t('Show it as it is on')}>
          <Segmented<string> label={t('Show it as it is on')} value={shownFor} onChange={setShownFor}
            options={[{ value: 'phone', label: t('Phone') }, { value: 'desktop', label: t('Computer') }, { value: 'tv', label: t('TV') }]} />
        </Row>
        <div className="ap-looks" role="radiogroup" aria-label={t('Looks')}>
          {looks.looks.map((l) => (
            <button key={l.id} type="button" role="radio" aria-checked={l.id === look} className={'layout-opt' + (l.id === look ? ' on' : '')} disabled={busy || !!looks.requiredLook || !l.allowed}
              onClick={() => void choose({ look: l.id, ...(chosen?.theme ? { theme: chosen.theme } : {}) })}>
              <LayoutThumb wire={wires[l.id] as WireMap | undefined} formFactor={shownFor as keyof WireMap} colours={{ bg: colours.bg, surface: colours.bg2, accent: colours.accent }} />
              <b>{l.name}</b>
              <span className="muted">{l.tagline}</span>
            </button>
          ))}
        </div>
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
