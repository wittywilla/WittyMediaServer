// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Skip times (WEB-665): the marked parts of a title (intro, recap, credits, adverts and the rest), typed as minutes and
// seconds or taken from where the preview is. A show has only its usual intro, for episodes without one of their own.
// What is set here by hand is left alone by scans and "Find intros".

import { useRef, useState } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input, Select } from '../../ui/Field'
import { ask, Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { editTitle, getMarkers, getTitleEditor, resetMarkers, setMarkers, type ItemMarkers, type SegmentKind, type TitleEditor } from '../api/client.generated'
import { useReload } from '../forms'
import { useSession } from '../session'
import { why } from '../words'
import { AdminOnly, undoBatches, useTitleTarget, Waiting, type Title, type TitleProps } from './common'
import { clock, handKinds, MARK_KINDS, markProblem, markRow, marksToSend, secondsOf, type MarkRow } from './rules.ts'
import { Preview } from './Preview'

const NAMES = ['introStart', 'introEnd'] as const

export function MarkersEditor(props: TitleProps) {
  return <AdminOnly heading={t('Skip times')} close={props.close}><Loaded {...props} /></AdminOnly>
}

function Loaded(props: TitleProps) {
  const target = useTitleTarget(props.itemId)
  if (!target.title) return <Waiting heading={t('Skip times')} failed={target.failed} retry={target.retry} close={props.close} />
  return target.title.target === 'show' ? <Editor {...props} title={target.title} /> : <Marks {...props} title={target.title} />
}

const kindName = (kind: SegmentKind) => {
  switch (kind) {
    case 'intro': return t('Intro')
    case 'recap': return t('Recap')
    case 'credits': return t('Credits')
    case 'preview': return t('Preview of what comes next')
    case 'commercial': return t('Advert break')
    case 'postcredits': return t('Scene after the credits')
    case 'custom': return t('Something else')
    default: return kind
  }
}

function Marks(props: TitleProps & { title: Title }) {
  const { http } = useSession()
  const { value, failed, reload, set } = useReload(() => getMarkers(http, props.title.id))
  // Drawn afresh after the marks are put back, so that the rows are the server's.
  const [drawn, setDrawn] = useState(0)
  if (!value) return <Waiting heading={t('Skip times')} failed={failed} retry={reload} close={props.close} />
  return <MarksForm key={drawn} {...props} marks={value} replaced={(now) => { set(now); setDrawn((n) => n + 1) }} />
}

function MarksForm({ title, marks, replaced, close, onChanged }: TitleProps & { title: Title; marks: ItemMarkers; replaced: (now: ItemMarkers) => void }) {
  const { http } = useSession()
  const [rows, setRows] = useState<MarkRow[]>(() => marks.segments.map(markRow))
  const [owned, setOwned] = useState<SegmentKind[]>(() => handKinds(marks.segments))
  const [changed, setChanged] = useState(false)
  const [add, setAdd] = useState<SegmentKind>('intro')
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  const at = useRef<() => number>(() => NaN)

  const own = (...kinds: SegmentKind[]) => { setOwned((was) => [...new Set([...was, ...kinds])]); setChanged(true); setErr('') }
  const change = (i: number, part: Partial<MarkRow>) => { own(rows[i].kind, part.kind ?? rows[i].kind); setRows((was) => was.map((r, n) => (n === i ? { ...r, ...part } : r))) }
  const remove = (i: number) => { own(rows[i].kind); setRows((was) => was.filter((_, n) => n !== i)) }
  const insert = () => { own(add); setRows((was) => [...was, { kind: add, start: '', end: '', action: '', label: '' }]) }
  const now = () => { const s = at.current(); return Number.isFinite(s) ? clock(Math.round(s * 10) / 10) : null }
  const send = marksToSend(rows, owned)

  const save = async () => {
    if (!send || busy) return
    setBusy(true); setErr('')
    try {
      await setMarkers(http, title.id, { segments: send })
      onChanged?.()
      toast(t('Skip times saved'))
      close()
    } catch (e) { setErr(why(e)); setBusy(false) }
  }
  const reset = async () => {
    if (!await ask({ title: t('Forget the times set by hand?'), body: t('The times from the files and what the server found are used again.'), confirm: t('Forget them'), danger: true })) return
    setBusy(true); setErr('')
    try { replaced(await resetMarkers(http, title.id)); onChanged?.() } catch (e) { setErr(why(e)); setBusy(false) }
  }
  const problem = (r: MarkRow) => (owned.includes(r.kind) ? markProblem(r) : null)

  return (
    <Dialog title={t('Skip times')} description={title.name} size="wide" onClose={close}
      actions={<>
        {marks.manual && <Button variant="ghost" disabled={busy} onClick={() => void reset()}>{t('Go by the files again')}</Button>}
        <Button variant="ghost" onClick={close}>{t('Cancel')}</Button>
        <Button variant="primary" busy={busy} disabled={!changed || !send} onClick={() => void save()}>{t('Save skip times')}</Button>
      </>}>
      <div className="te-stack">
        <p className="muted">{t('Type times as minutes and seconds, such as 1:05, or take them from the preview. An end left empty runs to the end of the title. Removing every part of one sort goes back to what the files say about it.')}</p>
        <Preview itemId={title.id} position={at} />
        {rows.length === 0 && <p className="muted">{t('Nothing is marked yet.')}</p>}
        {rows.map((r, i) => {
          const wrong = problem(r)
          const name = t('{kind}, part {n}', { kind: kindName(r.kind), n: i + 1 })
          return (
            <fieldset key={i} className="app-fieldset">
              <legend>{name}</legend>
              <div className="te-row">
                <Field label={t('What it is')}>
                  <Select value={r.kind} onChange={(e) => change(i, { kind: e.target.value })} options={[...new Set([...MARK_KINDS, r.kind])].map((k) => ({ value: k, label: kindName(k) }))} />
                </Field>
                <div className="te-row">
                  <Field label={t('Starts')} error={wrong === 'start' && r.start !== '' ? t('Type a time as minutes and seconds, such as 1:05.') : undefined}>
                    <Input inputMode="numeric" placeholder="0:00" value={r.start} onChange={(e) => change(i, { start: e.target.value })} />
                  </Field>
                  <Button size="sm" aria-label={t('Start {part} at the preview’s time', { part: name })} onClick={() => { const v = now(); if (v !== null) change(i, { start: v }) }}>{t('Use preview time')}</Button>
                </div>
                <div className="te-row">
                  <Field label={t('Ends')} error={wrong === 'end' ? t('Type a time as minutes and seconds, such as 1:05.') : wrong === 'order' ? t('It has to end after it starts.') : undefined}>
                    <Input inputMode="numeric" placeholder={t('End')} value={r.end} onChange={(e) => change(i, { end: e.target.value })} />
                  </Field>
                  <Button size="sm" aria-label={t('End {part} at the preview’s time', { part: name })} onClick={() => { const v = now(); if (v !== null) change(i, { end: v }) }}>{t('Use preview time')}</Button>
                </div>
                <Field label={t('While it plays')}>
                  <Select value={r.action} onChange={(e) => change(i, { action: e.target.value })} options={[{ value: '', label: t('The usual') }, { value: 'button', label: t('Offer a skip button') }, { value: 'auto', label: t('Skip it by itself') }, { value: 'mark', label: t('Only show where it is') }]} />
                </Field>
                <Field label={t('Name')} hint={t('Optional.')}>
                  <Input value={r.label} maxLength={200} onChange={(e) => change(i, { label: e.target.value })} />
                </Field>
                <Button size="sm" variant="ghost" aria-label={t('Remove {part}', { part: name })} onClick={() => remove(i)}>{t('Remove')}</Button>
              </div>
            </fieldset>
          )
        })}
        <div className="te-row">
          <Field label={t('Mark another part')}><Select value={add} onChange={(e) => setAdd(e.target.value)} options={MARK_KINDS.map((k) => ({ value: k, label: kindName(k) }))} /></Field>
          <Button size="sm" disabled={rows.length >= 200} onClick={insert}>{t('Add')}</Button>
        </div>
        {err && <p className="error" role="alert">{err}</p>}
      </div>
    </Dialog>
  )
}

function Editor(props: TitleProps & { title: Title }) {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => getTitleEditor(http, props.title.target, props.title.id))
  if (!value) return <Waiting heading={t('Skip times')} failed={failed} retry={reload} close={props.close} />
  return <Form {...props} ed={value} />
}

function Form({ title, ed, close, onChanged }: TitleProps & { title: Title; ed: TitleEditor }) {
  const { http } = useSession()
  const fields = ed.fields.filter((f) => (NAMES as readonly string[]).includes(f.name))
  const [typed, setTyped] = useState<Record<string, string>>(() => Object.fromEntries(fields.map((f) => [f.name, f.value ? clock(Number(f.value)) : ''])))
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  const changes = fields.flatMap((f) => {
    const s = secondsOf(typed[f.name] ?? '')
    const value = s === null ? '' : String(s)
    return Number.isNaN(s) || (typed[f.name] ?? '') === (f.value ? clock(Number(f.value)) : '') ? [] : [{ name: f.name, value }]
  })
  const bad = fields.some((f) => Number.isNaN(secondsOf(typed[f.name] ?? '')))
  const start = secondsOf(typed.introStart ?? ''), end = secondsOf(typed.introEnd ?? '')
  const backwards = start !== null && end !== null && end <= start
  const save = async () => {
    setBusy(true); setErr('')
    try {
      const r = await editTitle(http, title.target, title.id, { fields: changes })
      onChanged?.()
      toast(t('Skip times saved'), { action: { label: t('Undo'), run: () => void undoBatches(http, r.batch, onChanged) } })
      close()
    } catch (e) { setErr(why(e)); setBusy(false) }
  }
  return (
    <Dialog title={t('Skip times')} description={ed.name} onClose={close}
      actions={<>
        <Button variant="ghost" onClick={close}>{t('Cancel')}</Button>
        <Button variant="primary" busy={busy} disabled={!changes.length || bad || backwards} onClick={() => void save()}>{t('Save skip times')}</Button>
      </>}>
      <div className="te-stack">
        <p className="muted">{t('Used for every episode that has no intro of its own. Type times as minutes and seconds, such as 1:05. Leave them empty to go by the files.')}</p>
        {fields.map((f) => (
          <div key={f.name} className="te-field">
            <Field label={f.label} error={Number.isNaN(secondsOf(typed[f.name] ?? '')) ? t('Type a time as minutes and seconds, such as 1:05.') : undefined}>
              <Input inputMode="numeric" placeholder="0:00" value={typed[f.name] ?? ''} onChange={(e) => setTyped((x) => ({ ...x, [f.name]: e.target.value }))} />
            </Field>
          </div>
        ))}
        {!fields.length && <p className="muted">{t('This title has no skip times to set.')}</p>}
        {backwards && <p className="error" role="alert">{t('The intro has to end after it starts.')}</p>}
        {ed.introAuto && <p className="muted">{t('The end of the intro was found by the server.')}</p>}
        {err && <p className="error" role="alert">{err}</p>}
      </div>
    </Dialog>
  )
}
