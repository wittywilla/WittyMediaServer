// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Forms and controls (docs/SDUI.md, "Forms and controls"): a List row with a switch, a tick box, a radio, a choice, a field, a
// secret (a password or a pin), a path, a colour or a slider, and a Form that
// saves them together. Outside a Form a control runs its row's command when it changes (a switch as the server has already worked
// it out; the rest with the new value); inside one it runs nothing, and Save runs the Form's command with every named value.
import { createContext, useContext, useEffect, useState, type ReactNode } from 'react'
import { Button } from '../../ui/Button'
import { Input, Select, Switch, Textarea } from '../../ui/Field'
import { formValues, saveAction, withValue } from '../formsModel'
import type { ViewOf } from '../model'
import type { Action, Control, Node } from '../screens'
import { drawn, focusOf, usePage } from './context'
import { t, said } from '../../i18n'

// What a Form is holding: values by control name, and whether it is in one.
type FormState = { values: Record<string, unknown>; set: (name: string, v: unknown) => void } | null
const FormCtx = createContext<FormState>(null)

/** What a command's Answer said is wrong, by the name of the control it is about (shown under it until it changes). */
export const ControlErrors = createContext<Record<string, string>>({})

export function ControlView({ control, label, about, action, focus }: { control: Control; label: string; about?: string; action: Action | undefined; focus?: Pick<Node, 'id' | 'focus'> }) {
  const page = usePage()
  const form = useContext(FormCtx)
  const name = control.name || ''
  const [local, setLocal] = useState<unknown>(control.value)
  // A value the server sets afterwards (an Answer's `set`: a picker's choice) is the control's new value.
  useEffect(() => { setLocal(control.value) }, [control.value])
  const error = useContext(ControlErrors)[name] as string | undefined
  const [errorFor, setErrorFor] = useState<unknown>(undefined)
  useEffect(() => { if (error) setErrorFor(value) }, [error]) // eslint-disable-line react-hooks/exhaustive-deps
  const value = form && name in form.values ? form.values[name] : local
  const change = (v: unknown, run: boolean) => {
    setLocal(v)
    if (form) { if (name) form.set(name, v); return }
    if (run && !page.inert) page.act(withValue(action, control, v))
  }
  const off = !!control.disabled || !!page.inert
  const id = 'sdui-c-' + name
  const shownError = error && errorFor === value ? error : ''
  const why = shownError ? <span className="sdui-control-error" role="alert" id={id + 'w'}>{shownError}</span>
    : control.disabled && control.why ? <span className="muted sdui-control-why" id={id + 'w'}>{said(control.why)}</span> : null
  const described = [about, why && id + 'w'].filter(Boolean).join(' ') || undefined
  const at = focus && focusOf(focus)
  // What the row's control is and how it stands, for the golden layout's reader (tests/screens/read.ts).
  const box = { className: 'sdui-control', 'data-kind': control.type, 'data-input': control.input || undefined, 'data-unit': control.unit || undefined }
  const typed = (v: string) => change(v, false)
  const send = () => { if (!form && !page.inert) page.act(withValue(action, control, value)) }
  switch (control.type) {
    case 'secret': return <span {...box} data-set={control.hasValue ? '' : undefined}>{why}<SecretInput at={at} label={label} described={described} off={off} control={control} value={typeof value === 'string' ? value : ''} typed={typed} send={send} /></span>
    case 'check': case 'radio': return <span {...box}>{why}<input {...at} type={control.type === 'check' ? 'checkbox' : 'radio'} className="sdui-tick" aria-label={label} aria-describedby={described} disabled={off} checked={value === true} onChange={(e) => change(e.target.checked, true)} /></span>
    case 'colour': return <span {...box}>{why}<input {...at} type="color" className="sdui-colour" aria-label={label} aria-describedby={described} disabled={off} value={String(value || '#000000')} onChange={(e) => typed(e.target.value)} onBlur={send} /></span>
    case 'switch': return <span {...box}>{why}<Switch {...at} aria-describedby={described} label={label} checked={value === true} disabled={off} onChange={(v) => change(v, true)} /></span>
    case 'select': return <span {...box}>{why}<Select {...at} inputSize="sm" aria-label={label} aria-describedby={described} disabled={off} value={String(value ?? '')} options={(control.options || []).map((o) => ({ value: o.value, label: said(o.label) }))} onChange={(e) => change(e.target.value, true)} /></span>
    case 'field': case 'path':
      if (control.multiline) return <span {...box}>{why}<Textarea {...at} aria-label={label} aria-describedby={described} disabled={off} placeholder={said(control.placeholder) || undefined} maxLength={control.maxLength} value={String(value ?? '')} onChange={(e) => typed(e.target.value)} onBlur={send} /></span>
      return <span {...box}>{why}<Input {...at} inputSize="sm" aria-label={label} aria-describedby={described} disabled={off} type={control.type === 'field' && control.input && FIELD_TYPES.has(control.input) ? control.input : 'text'}
      placeholder={said(control.placeholder) || undefined} maxLength={control.maxLength} value={String(value ?? '')} onChange={(e) => typed(e.target.value)} spellCheck={control.type === 'path' ? false : undefined}
      onBlur={send} onKeyDown={(e) => { if (e.key === 'Enter' && !form) page.act(withValue(action, control, value)) }} /></span>
    case 'slider': return <span {...box}>{why}<input {...at} type="range" className="sdui-slider" aria-label={label} aria-describedby={described} disabled={off} min={control.min ?? 0} max={control.max ?? 100} step={control.step ?? 1} value={Number(value ?? control.min ?? 0)}
      onChange={(e) => change(Number(e.target.value), false)} onPointerUp={() => { if (!form && !page.inert) page.act(withValue(action, control, value)) }} onKeyUp={() => { if (!form && !page.inert) page.act(withValue(action, control, value)) }} />{control.unit && <span className="muted">{Number(value ?? 0)} {said(control.unit)}</span>}</span>
  }
}

// The kinds of text a field asks for as they are (a password or a pin is a secret, never a field).
const FIELD_TYPES = new Set(['number', 'url', 'search', 'email', 'time', 'date'])

// A password or a pin: always masked, never shown as it is stored (the page never has it), and sent only when a new one is
// typed. A stored one shows eight dots and is read as set. Show and Hide only when the page allows it; no copying it out,
// and nothing the browser would check or correct it with.
function SecretInput({ at, label, described, off, control, value, typed, send }: { at: ReturnType<typeof focusOf> | undefined; label: string; described?: string; off: boolean; control: Control; value: string; typed: (v: string) => void; send: () => void }) {
  const [shown, setShown] = useState(false)
  const pin = control.input === 'pin'
  const setId = 'sdui-set-' + (control.name || label)
  const stored = !!control.hasValue && !value
  const no = (e: { preventDefault: () => void }) => e.preventDefault()
  return <>
    <Input {...at} inputSize="sm" type={shown ? 'text' : 'password'} aria-label={label} aria-describedby={[described, stored && setId].filter(Boolean).join(' ') || undefined} disabled={off}
      inputMode={pin ? 'numeric' : undefined} pattern={pin ? '[0-9]*' : undefined} maxLength={control.maxLength} autoComplete={control.autocomplete || 'off'}
      spellCheck={false} autoCorrect="off" autoCapitalize="off" placeholder={stored ? '••••••••' : said(control.placeholder) || undefined}
      value={value} onChange={(e) => typed(pin ? e.target.value.replace(/\D/g, '') : e.target.value)} onCopy={no} onCut={no}
      onBlur={() => { if (value) send() }} onKeyDown={(e) => { if (e.key === 'Enter' && value) send() }} />
    {stored && <span id={setId} className="sr-only">{t('Set')}</span>}
    {control.reveal && <Button variant="ghost" size="sm" aria-pressed={shown} disabled={off} onClick={() => setShown((x) => !x)}>{shown ? t('Hide') : t('Show')}</Button>}
  </>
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
          <Button type="submit" variant="primary" data-button="main" busy={busy} disabled={!changed || page.inert}>{said(submitLabel) || t('Save')}</Button>
          {cancelLabel && <Button variant="ghost" data-button="" onClick={() => !page.inert && page.act({ type: 'back' })}>{said(cancelLabel)}</Button>}
        </div>
      </form>
    </FormCtx.Provider>
  )
}
