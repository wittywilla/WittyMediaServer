// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useId, useState } from 'react'
import { t, tx } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { Segmented } from '../../../ui/Choice'
import { Input, Select, Switch, Textarea } from '../../../ui/Field'
import { Row } from '../../ui/parts'
import { limitsOf, type FieldSpec, type Get } from './model'

type Props = { field: FieldSpec; saved: unknown; value: unknown; get: Get; set: (v: unknown) => void; note?: string; error?: string }

export function FieldRow({ field: f, saved, value, get, set, note, error }: Props) {
  const errorId = useId()
  const title = f.title()
  const disabled = !!f.disabledIf?.(get)
  const bad = { 'aria-invalid': error ? true : undefined, 'aria-describedby': error ? errorId : undefined } as const
  const l = limitsOf(f)
  const stack = f.kind === 'lines' || f.kind === 'custom' || (f.kind === 'text' && !!f.mono) || f.kind === 'secret'
  let control
  switch (f.kind) {
    case 'switch':
      control = <Switch label={title} checked={value === true} disabled={disabled} onChange={set} {...bad} />
      break
    case 'choice': {
      const options = f.options(get)
      const now = String(value ?? '')
      // Set by another app to something not offered: shown as it is, and kept until something else is chosen.
      if (!options.some((o) => o.value === now)) options.push({ value: now, label: now || t('Not set') })
      control = f.segmented
        ? <Segmented label={title} value={now} onChange={set} options={options.map((o) => ({ ...o, disabled }))} />
        : <Select aria-label={title} value={now} disabled={disabled} options={options} onChange={(e) => set(e.target.value)} {...bad} />
      break
    }
    case 'number': {
      const scale = f.scale ?? 1
      control = (
        <span className="sf-number">
          <Input type="number" inputMode={scale > 1 ? 'decimal' : 'numeric'} aria-label={title} value={String(value ?? '')} disabled={disabled}
            min={f.zeroOr !== undefined ? 0 : l.minimum === undefined ? undefined : l.minimum / scale} max={l.maximum === undefined ? undefined : l.maximum / scale}
            step="any" onChange={(e) => set(e.target.value)} {...bad} />
          {f.unit && <span className="sf-unit">{f.unit()}</span>}
          {f.zeroMeans && value === '0' && <span className="set-pill">{f.zeroMeans()}</span>}
        </span>
      )
      break
    }
    case 'text':
      control = <Input className={f.mono ? 'sf-mono' : undefined} aria-label={title} value={String(value ?? '')} disabled={disabled} maxLength={l.maxLength} placeholder={f.placeholder} spellCheck={false} autoComplete="off" onChange={(e) => set(e.target.value)} {...bad} />
      break
    case 'secret':
      control = <Secret label={title} isSet={saved === true} value={value as string | undefined} disabled={disabled} maxLength={l.maxLength} set={set} bad={bad} />
      break
    case 'lines':
      control = <Textarea aria-label={title} rows={4} value={((value as string[] | undefined) ?? []).join('\n')} disabled={disabled} spellCheck={false} onChange={(e) => set(e.target.value.split('\n'))} {...bad} />
      break
    case 'custom':
      control = f.render({ value, set, get, disabled })
      break
    case 'info':
      control = f.show()
      break
  }
  return (
    <div className="sf-field" id={f.id}>
      {note && <p className="set-prose">{tx(note)}</p>}
      <Row label={title} desc={f.desc?.()} stack={stack}>{control}</Row>
      {f.extra?.(get)}
      {error && <p className="ui-field-error" id={errorId} role="alert">{error}</p>}
    </div>
  )
}

// A key or PIN. The saved one is never sent here, so it shows only as set. value: undefined keeps it, empty takes it
// away, text replaces it.
function Secret({ label, isSet, value, set, disabled, maxLength, bad }: { label: string; isSet: boolean; value: string | undefined; set: (v: unknown) => void; disabled: boolean; maxLength?: number; bad: { 'aria-invalid'?: boolean; 'aria-describedby'?: string } }) {
  const [open, setOpen] = useState(false)
  const removing = isSet && value === ''
  const typing = !removing && (open || !!value)
  return (
    <div className="sf-secret">
      {typing ? (
        <>
          <Input type="password" className="sf-mono" aria-label={label} value={value ?? ''} disabled={disabled} maxLength={maxLength} autoComplete="new-password" spellCheck={false} autoFocus={open} onChange={(e) => set(e.target.value || undefined)} {...bad} />
          <Button size="sm" onClick={() => { setOpen(false); set(undefined) }}>{isSet ? t('Keep the saved one') : t('Cancel')}</Button>
        </>
      ) : (
        <>
          <span className="set-pill" role="status">{removing ? t('Will be removed when you save') : isSet ? t('Set') : t('Not set')}</span>
          {removing
            ? <Button size="sm" onClick={() => set(undefined)}>{t('Keep it')}</Button>
            : <Button size="sm" disabled={disabled} aria-label={isSet ? t('Change {name}', { name: label }) : t('Add {name}', { name: label })} onClick={() => setOpen(true)}>{isSet ? t('Change') : t('Add')}</Button>}
          {isSet && !removing && <Button size="sm" variant="ghost" disabled={disabled} aria-label={t('Remove {name}', { name: label })} onClick={() => set('')}>{t('Remove')}</Button>}
        </>
      )}
    </div>
  )
}
