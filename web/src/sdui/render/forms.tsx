// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Forms and controls (docs/SDUI.md, "Forms and controls"; WittyModule docs/screens/admin-screens.md): a List row with a
// switch, a tick box, a radio, a choice, a field, a secret (a password or a pin), a path, a colour or a slider, and a Form
// that saves them together. Outside a Form a control runs its row's command when it changes, or its own `save`; inside
// one it runs nothing, and Save runs the Form's command with every named value. What shows, what can be changed, what is
// sent and what is wrong are worked out in ../controlsModel.ts.
import { elsewhere } from '../../elsewhere'
import { createContext, useContext, useEffect, useId, useMemo, useRef, useState, type ReactNode } from 'react'
import { Button } from '../../ui/Button'
import { Input, Select, Switch, Textarea } from '../../ui/Field'
import { changed, enabled, formValues, keyOf, problemOf, problems, sent, shown, valueOf, withChanges, type Changes } from '../controlsModel'
import { saveAction, withValue } from '../formsModel'
import type { ViewOf } from '../model'
import type { Action, Control, FormProps, Node } from '../screens'
import { drawn, focusOf, usePage } from './context'
import { t, tx } from '../../i18n'

// What a Form, or a List outside one, is holding.
type Scope = { changes: Changes; set: (key: string, v: unknown) => void; forget: (key: string) => void; form: boolean; tried: boolean; off: boolean }
const ScopeCtx = createContext<Scope | null>(null)
// The rows a control is one of, with what has been changed: what its conditions are about.
const RowsCtx = createContext<Node[]>([])

/** What a command's Answer said is wrong, by the name of the control it is about (shown under it until it changes). */
export const ControlErrors = createContext<Record<string, string>>({})
/** What an Answer's `set` gave controls of this page (a picker's choice), counted so that the same again is new. */
export const ControlSets = createContext<{ n: number; values: Record<string, unknown> }>({ n: 0, values: {} })

function useScope(nodes: Node[] | undefined, form: boolean): Scope {
  const [changes, setChanges] = useState<Changes>({})
  // Read again, a control whose value the server changed takes the server's; a typed secret has been sent and goes.
  const was = useRef(nodes)
  useEffect(() => {
    const before = was.current
    was.current = nodes
    if (before === nodes) return
    const old = served(before), now = served(nodes)
    setChanges((c) => {
      const kept = Object.entries(c).filter(([k]) => k in now && !now[k].secret && JSON.stringify(old[k]?.value) === JSON.stringify(now[k].value))
      return kept.length === Object.keys(c).length ? c : Object.fromEntries(kept)
    })
  }, [nodes])
  const sets = useContext(ControlSets)
  const seen = useRef(sets.n)
  useEffect(() => {
    if (seen.current === sets.n) return
    seen.current = sets.n
    if (!form) return // outside a Form the page's own value was set
    const here = served(nodes)
    const mine = Object.entries(sets.values).filter(([k]) => k in here)
    if (mine.length) setChanges((c) => ({ ...c, ...Object.fromEntries(mine) }))
  }, [sets, nodes, form])
  return useMemo(() => ({
    changes, form, tried: false, off: false,
    set: (key, v) => setChanges((c) => ({ ...c, [key]: v })),
    forget: (key) => setChanges((c) => { const { [key]: _, ...rest } = c; return rest }),
  }), [changes, form])
}

const served = (nodes: Node[] | undefined, out: Record<string, { value: unknown; secret: boolean }> = {}) => {
  for (const n of nodes || []) {
    const c = (n.props as { control?: Control } | undefined)?.control
    if (c && keyOf(c) && !(c.type === 'radio' && c.option && c.value !== true && keyOf(c) in out)) out[keyOf(c)] = { value: c.type === 'radio' && c.option ? (c.value === true ? c.option : null) : c.value, secret: c.type === 'secret' }
    served(n.children, out)
  }
  return out
}

/** A List's rows: those that show, each knowing the others. Outside a Form the List itself holds what is being typed. */
export function ControlRows({ nodes, children }: { nodes: Node[]; children: (shows: (n: Node) => boolean) => ReactNode }) {
  const outer = useContext(ScopeCtx)
  const own = useScope(outer ? undefined : nodes, false)
  const scope = outer || own
  const rows = useMemo(() => withChanges(nodes, scope.changes), [nodes, scope.changes])
  const showing = useMemo(() => new Set(rows.filter((r) => shown(r, rows)).map((r) => r.id)), [rows])
  return <ScopeCtx.Provider value={scope}><RowsCtx.Provider value={rows}>{children((n) => showing.has(n.id))}</RowsCtx.Provider></ScopeCtx.Provider>
}

/** Whether a row that a Form holds itself shows now. */
export function useShown(n: Node): boolean {
  const rows = useContext(RowsCtx)
  return !rows.some((r) => r.id === n.id) || shown(rows.find((r) => r.id === n.id)!, rows)
}

export function ControlView({ control, label, about, action, focus }: { control: Control; label: string; about?: string; action: Action | undefined; focus?: Pick<Node, 'id' | 'focus'> }) {
  const page = usePage()
  const scope = useContext(ScopeCtx)
  const rows = useContext(RowsCtx)
  const [alone, setAlone] = useState<unknown>(undefined)
  const [left, setLeft] = useState(false)
  const name = control.name || ''
  const key = keyOf(control)
  const kept = scope && key ? (Object.hasOwn(scope.changes, key) ? scope.changes[key] : undefined) : alone
  const chosen = control.type === 'radio' && control.option && typeof kept === 'string' ? kept === control.option : kept
  const value = chosen === undefined ? control.value : chosen
  const put = (v: unknown) => { if (scope && key) scope.set(key, control.type === 'radio' && control.option ? control.option : v); else setAlone(v) }
  const back = () => { if (scope && key) scope.forget(key); else setAlone(undefined) }
  useEffect(() => { setAlone(undefined) }, [control.value])

  const told = useContext(ControlErrors)[name] || control.error
  const [toldOf, setToldOf] = useState<unknown>(undefined)
  useEffect(() => { if (told) setToldOf(value) }, [told]) // eslint-disable-line react-hooks/exhaustive-deps
  const wrong = problemOf(control, value, (other) => valueOf(rows, other))
  const shownError = told && JSON.stringify(toldOf) === JSON.stringify(value) ? tx(told) : (left || scope?.tried) ? wrong : ''

  // Runs what a change outside a Form runs: the control's own save (in a Form too), or its row's command. One that
  // fails puts the control back as it was.
  const run = (v: unknown) => {
    if (page.inert || problemOf(control, v, (other) => valueOf(rows, other))) return
    const given = sent(control, v)
    const a = control.save ? { ...control.save, params: { ...control.save.params, value: given, name, values: { [name]: given } } } : scope?.form ? undefined : withValue(action, control, given)
    if (!a) return
    const done = page.act(a)
    if (done) void done.then((ok) => { if (!ok) back() })
  }
  const change = (v: unknown) => { put(v); run(v) }
  const typed = (v: unknown) => put(v)
  // Left, or Enter: what was typed is sent once it is something else than the server has.
  const send = () => { setLeft(true); if (value !== undefined && JSON.stringify(sent(control, value)) !== JSON.stringify(sent(control, control.value))) run(value) }

  const can = !scope?.off && enabled(control, rows)
  const off = !can || !!page.inert
  const id = useId()
  const why = shownError ? <span className="sdui-control-error" role="alert" id={id}>{shownError}</span>
    : !can && control.why ? <span className="muted sdui-control-why" id={id}>{tx(control.why)}</span> : null
  const common = {
    ...(focus && focusOf(focus)), 'aria-label': label, 'aria-describedby': [about, why && id].filter(Boolean).join(' ') || undefined, disabled: off,
    'aria-invalid': shownError ? true : undefined, 'data-control': key || undefined,
  }
  // What the row's control is and how it stands, for the golden layout's reader (tests/screens/read.ts).
  const box = { className: 'sdui-control', 'data-kind': control.type, 'data-input': control.input || undefined, 'data-unit': control.unit || undefined }
  const enter = (e: React.KeyboardEvent) => { if (e.key === 'Enter' && !scope?.form) send() }
  const text = Array.isArray(value) ? value.join('\n') : String(value ?? '')
  const limits = { placeholder: tx(control.placeholder) || undefined, maxLength: control.maxLength, required: control.required }
  switch (control.type) {
    case 'secret': return <span {...box} data-set={control.hasValue ? '' : undefined}>{why}<SecretInput common={common} control={control} value={typeof value === 'string' ? value : ''} typed={typed} send={send} /></span>
    case 'check': case 'radio': return <span {...box}>{why}<input {...common} type={control.type === 'check' ? 'checkbox' : 'radio'} name={control.type === 'radio' && name ? 'sdui-' + name : undefined} required={control.required} className="sdui-tick" checked={value === true} onChange={(e) => change(e.target.checked)} /></span>
    case 'colour': return (
      <span {...box}>{why}
        <input {...common} type="color" className="sdui-colour" data-none={text === '' ? '' : undefined} value={/^#[0-9a-f]{6}$/i.test(text) ? text : '#000000'} onChange={(e) => typed(e.target.value)} onBlur={send} />
        {control.allowEmpty && <Button variant="ghost" size="sm" disabled={off} aria-pressed={text === ''} onClick={() => change('')}>{t('None')}</Button>}
      </span>
    )
    case 'switch': return <span {...box}>{why}<Switch {...common} label={label} checked={value === true} onChange={(v) => change(v)} /></span>
    case 'select': return <span {...box}>{why}<Select {...common} inputSize="sm" required={control.required} value={text} options={(control.options || []).map((o) => ({ value: o.value, label: tx(o.label) }))} onChange={(e) => change(e.target.value)} /></span>
    case 'path': {
      const browse = control.browse
      return (
        <span {...box}>{why}
          {control.multiple
            ? <Textarea {...common} {...limits} rows={Math.max(2, text.split('\n').length)} spellCheck={false} value={text} onChange={(e) => typed(e.target.value.split('\n'))} onBlur={() => { if (Array.isArray(value)) typed(value.map((x) => String(x).trim()).filter(Boolean)); send() }} />
            : <Input {...common} {...limits} inputSize="sm" value={text} spellCheck={false} autoCapitalize="off" autoCorrect="off" onChange={(e) => typed(e.target.value)} onBlur={send} onKeyDown={enter} />}
          {browse && <Button size="sm" disabled={off} aria-label={t('Browse for {what}', { what: label })} onClick={() => page.act(browse)}>{t('Browse')}</Button>}
        </span>
      )
    }
    case 'field':
      if (control.multiline) return <span {...box}>{why}<Textarea {...common} {...limits} value={text} onChange={(e) => typed(e.target.value)} onBlur={send} /></span>
      return <span {...box}>{why}<Input {...common} {...limits} inputSize="sm" type={control.input && FIELD_TYPES.has(control.input) ? control.input : 'text'} min={control.min} max={control.max} step={control.step ?? (control.input === 'number' ? 'any' : undefined)}
        autoComplete={control.autocomplete} value={text} onChange={(e) => typed(e.target.value)} onBlur={send} onKeyDown={enter} />{control.unit && <span className="muted">{tx(control.unit)}</span>}</span>
    case 'slider': return <span {...box}>{why}<input {...common} type="range" className="sdui-slider" min={control.min ?? 0} max={control.max ?? 100} step={control.step ?? 1} value={Number(value ?? control.min ?? 0)}
      aria-valuetext={control.unit ? `${Number(value ?? 0)} ${tx(control.unit)}` : undefined} onChange={(e) => typed(Number(e.target.value))} onPointerUp={send} onKeyUp={send} />{control.unit && <span className="muted">{Number(value ?? 0)} {tx(control.unit)}</span>}</span>
  }
}

// The kinds of text a field asks for as they are (a password or a pin is a secret, never a field).
const FIELD_TYPES = new Set(['number', 'url', 'search', 'email', 'time', 'date'])

type Common = { 'aria-label': string; 'aria-describedby': string | undefined; disabled: boolean; 'aria-invalid': boolean | undefined; 'data-control': string | undefined }

// A password or a pin: always masked, never shown as it is stored (the page never has it), and sent only when a new one is
// typed. A stored one shows eight dots and is read as set. Show and Hide only when the page allows it; no copying it out,
// and nothing the browser would check or correct it with.
function SecretInput({ common, control, value, typed, send }: { common: Common; control: Control; value: string; typed: (v: string) => void; send: () => void }) {
  const [seen, setSeen] = useState(false)
  const pin = control.input === 'pin'
  const setId = useId()
  const stored = !!control.hasValue && !value
  const no = (e: { preventDefault: () => void }) => e.preventDefault()
  // On the Connect page no password is typed into a screen a server describes: all servers share the page's address.
  if (elsewhere()) return <p className="muted">{t('Passwords are set on your server’s own network, not from here.')}</p>
  return <>
    <Input {...common} inputSize="sm" type={seen ? 'text' : 'password'} aria-describedby={[common['aria-describedby'], stored && setId].filter(Boolean).join(' ') || undefined}
      inputMode={pin ? 'numeric' : undefined} pattern={pin ? '[0-9]*' : undefined} maxLength={control.maxLength} autoComplete={control.autocomplete || 'off'} required={control.required && !control.hasValue}
      spellCheck={false} autoCorrect="off" autoCapitalize="off" placeholder={stored ? '••••••••' : tx(control.placeholder) || undefined}
      value={value} onChange={(e) => typed(pin ? e.target.value.replace(/\D/g, '') : e.target.value)} onCopy={no} onCut={no}
      onBlur={send} onKeyDown={(e) => { if (e.key === 'Enter' && value) send() }} />
    {stored && <span id={setId} className="sr-only">{t('Set')}</span>}
    {control.reveal && <Button variant="ghost" size="sm" aria-pressed={seen} disabled={common.disabled} onClick={() => setSeen((x) => !x)}>{seen ? t('Hide') : t('Show')}</Button>}
  </>
}

// The Form: its children (Lists, Text, Notices), then Save and Cancel. Save is off until something has changed, unless
// the page says that what it opened with can be sent as it is (sendAsIs). With
// something wrong it says what, beside each, and goes to the first instead of sending. A Form with no action is only
// shown: its controls are off, with no buttons.
export function FormView({ view, children }: { view: ViewOf<'Form'>; children: ReactNode }) {
  const page = usePage()
  const { submitLabel, cancelLabel, sendAsIs } = (view.node.props || {}) as FormProps & { sendAsIs?: boolean }
  const { action, children: nodes } = view.node
  const title = view.text.title
  const id = 'sdui-h-' + view.id
  const held = useScope(nodes, true)
  const [busy, setBusy] = useState(false)
  const [tried, setTried] = useState(false)
  const scope = useMemo(() => ({ ...held, tried, off: !action }), [held, tried, action])
  const box = useRef<HTMLFormElement | null>(null)
  const rows = useMemo(() => withChanges(nodes || [], scope.changes), [nodes, scope.changes])
  // A Form with nothing to fill in (a confirmation) can always be sent.
  const asks = Object.keys(served(nodes)).length > 0
  const ready = !asks || sendAsIs === true || changed(nodes, scope.changes)
  const save = async () => {
    if (!ready || busy || page.inert) return
    const wrong = Object.keys(problems(nodes, scope.changes))
    if (wrong.length) {
      setTried(true)
      Array.from(box.current?.querySelectorAll<HTMLElement>('[data-control]') || []).find((c) => c.dataset.control === wrong[0])?.focus()
      return
    }
    setTried(false)
    setBusy(true)
    try { await page.act(saveAction(action, formValues(nodes, scope.changes)), view) } finally { setBusy(false) }
  }
  return (
    <ScopeCtx.Provider value={scope}>
      <RowsCtx.Provider value={rows}>
        <form {...drawn(view)} ref={box} noValidate className="sdui-form" aria-labelledby={title ? id : undefined} aria-label={title ? undefined : view.label} onSubmit={(e) => { e.preventDefault(); void save() }}>
          {title && <div className="hub-head"><div className="sdui-head-text"><h2 id={id} data-part="title">{title}</h2></div></div>}
          {children}
          {action && <div className="sdui-form-actions">
            <Button type="submit" variant="primary" data-button="main" busy={busy} disabled={!ready || page.inert}>{tx(submitLabel) || t('Save')}</Button>
            {cancelLabel && <Button variant="ghost" data-button="" onClick={() => !page.inert && page.act({ type: 'back' })}>{tx(cancelLabel)}</Button>}
          </div>}
        </form>
      </RowsCtx.Provider>
    </ScopeCtx.Provider>
  )
}
