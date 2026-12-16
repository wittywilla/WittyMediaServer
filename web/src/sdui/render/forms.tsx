// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Forms and controls (docs/SDUI.md, "Forms and controls"): a List row with a switch, a choice, a field or a slider, and a Form that
// saves them together. Outside a Form a control runs its row's command when it changes (a switch as the server has already worked
// it out; the rest with the new value); inside one it runs nothing, and Save runs the Form's command with every named value.
import { createContext, useContext, useState, type ReactNode } from 'react'
import { Button } from '../../ui/Button'
import { Input, Select, Switch } from '../../ui/Field'
import { formValues, saveAction, withValue } from '../formsModel'
import type { ViewOf } from '../model'
import type { Action, Control, Node } from '../screens'
import { drawn, focusOf, usePage } from './context'
import { t, tx } from '../../i18n'

// What a Form is holding: values by control name, and whether it is in one.
type FormState = { values: Record<string, unknown>; set: (name: string, v: unknown) => void } | null
const FormCtx = createContext<FormState>(null)

export function ControlView({ control, label, about, action, focus }: { control: Control; label: string; about?: string; action: Action | undefined; focus?: Pick<Node, 'id' | 'focus'> }) {
  const page = usePage()
  const form = useContext(FormCtx)
  const name = control.name || ''
  const [local, setLocal] = useState<unknown>(control.value)
  const value = form && name in form.values ? form.values[name] : local
  const change = (v: unknown, run: boolean) => {
    setLocal(v)
    if (form) { if (name) form.set(name, v); return }
    if (run && !page.inert) page.act(withValue(action, control, v))
  }
  const off = !!control.disabled || !!page.inert
  const id = 'sdui-c-' + name
  const why = control.disabled && control.why ? <span className="muted sdui-control-why" id={id + 'w'}>{tx(control.why)}</span> : null
  const described = [about, why && id + 'w'].filter(Boolean).join(' ') || undefined
  const at = focus && focusOf(focus)
  switch (control.type) {
    case 'switch': return <span className="sdui-control">{why}<Switch {...at} aria-describedby={described} label={label} checked={value === true} disabled={off} onChange={(v) => change(v, true)} /></span>
    case 'select': return <span className="sdui-control">{why}<Select {...at} inputSize="sm" aria-label={label} aria-describedby={described} disabled={off} value={String(value ?? '')} options={(control.options || []).map((o) => ({ value: o.value, label: tx(o.label) }))} onChange={(e) => change(e.target.value, true)} /></span>
    case 'field': return <span className="sdui-control">{why}<Input {...at} inputSize="sm" aria-label={label} aria-describedby={described} disabled={off} type={control.input === 'number' ? 'number' : control.input === 'url' ? 'url' : control.input === 'search' ? 'search' : 'text'}
      placeholder={tx(control.placeholder) || undefined} maxLength={control.maxLength} value={String(value ?? '')} onChange={(e) => change(e.target.value, false)}
      onBlur={() => { if (!form && !page.inert) page.act(withValue(action, control, value)) }} onKeyDown={(e) => { if (e.key === 'Enter' && !form) page.act(withValue(action, control, value)) }} /></span>
    case 'slider': return <span className="sdui-control">{why}<input {...at} type="range" className="sdui-slider" aria-label={label} aria-describedby={described} disabled={off} min={control.min ?? 0} max={control.max ?? 100} step={control.step ?? 1} value={Number(value ?? control.min ?? 0)}
      onChange={(e) => change(Number(e.target.value), false)} onPointerUp={() => { if (!form && !page.inert) page.act(withValue(action, control, value)) }} onKeyUp={() => { if (!form && !page.inert) page.act(withValue(action, control, value)) }} />{control.unit && <span className="muted">{Number(value ?? 0)} {tx(control.unit)}</span>}</span>
  }
}

// The Form: its children (Lists, Text, Notices), then Save and Cancel. Save is off until something has changed.
export function FormView({ view, children }: { view: ViewOf<'Form'>; children: ReactNode }) {
  const page = usePage()
  const { submitLabel, cancelLabel } = view.node.props || {}
  const { action, children: nodes } = view.node
  const title = view.text.title
  const id = 'sdui-h-' + view.id
  const [values, setValues] = useState<Record<string, unknown>>({})
  const [busy, setBusy] = useState(false)
  const changed = Object.keys(values).length > 0
  const save = () => {
    if (!changed || page.inert) return
    setBusy(true)
    page.act(saveAction(action, formValues(nodes, values)))
    window.setTimeout(() => { setBusy(false); setValues({}) }, 600)
  }
  return (
    <FormCtx.Provider value={{ values, set: (n, v) => setValues((x) => ({ ...x, [n]: v })) }}>
      <form {...drawn(view)} className="sdui-form" aria-labelledby={title ? id : undefined} aria-label={title ? undefined : view.label} onSubmit={(e) => { e.preventDefault(); save() }}>
        {title && <h2 id={id} className="sdui-form-title" data-part="title">{title}</h2>}
        {children}
        <div className="sdui-form-actions">
          <Button type="submit" variant="primary" data-button="main" busy={busy} disabled={!changed || page.inert}>{tx(submitLabel) || t('Save')}</Button>
          {cancelLabel && <Button variant="ghost" data-button="" onClick={() => !page.inert && page.act({ type: 'back' })}>{tx(cancelLabel)}</Button>}
        </div>
      </form>
    </FormCtx.Provider>
  )
}
