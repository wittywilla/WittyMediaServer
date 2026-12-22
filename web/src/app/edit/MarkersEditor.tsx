// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Skip times (WEB-665): where the intro starts and ends, typed as minutes and seconds or taken from where the preview
// is. What is set here is locked, so a scan or "Find intros" leaves it.

import { useRef, useState } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input } from '../../ui/Field'
import { Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { editTitle, getTitleEditor, type TitleEditor } from '../api/client.generated'
import { useReload } from '../forms'
import { useSession } from '../session'
import { why } from '../words'
import { AdminOnly, undoBatches, useTitleTarget, Waiting, type Title, type TitleProps } from './common'
import { clock, secondsOf } from './rules.ts'
import { Preview } from './Preview'

const NAMES = ['introStart', 'introEnd'] as const

export function MarkersEditor(props: TitleProps) {
  return <AdminOnly heading={t('Skip times')} close={props.close}><Loaded {...props} /></AdminOnly>
}

function Loaded(props: TitleProps) {
  const target = useTitleTarget(props.itemId)
  if (!target.title) return <Waiting heading={t('Skip times')} failed={target.failed} retry={target.retry} close={props.close} />
  return <Editor {...props} title={target.title} />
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
  const at = useRef<() => number>(() => NaN)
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
        <p className="muted">{title.target === 'show'
          ? t('Used for every episode that has no intro of its own. Type times as minutes and seconds, such as 1:05. Leave them empty to go by the files.')
          : t('Type times as minutes and seconds, such as 1:05, or take them from the preview. Leave them empty to go by the file.')}</p>
        {title.target === 'item' && <Preview itemId={title.id} position={at} />}
        {fields.map((f) => (
          <div key={f.name} className="te-field">
            <Field label={f.label} error={Number.isNaN(secondsOf(typed[f.name] ?? '')) ? t('Type a time as minutes and seconds, such as 1:05.') : undefined}>
              <Input inputMode="numeric" placeholder="0:00" value={typed[f.name] ?? ''} onChange={(e) => setTyped((x) => ({ ...x, [f.name]: e.target.value }))} />
            </Field>
            {title.target === 'item' && <Button size="sm" onClick={() => { const s = at.current(); if (Number.isFinite(s)) setTyped((x) => ({ ...x, [f.name]: clock(Math.round(s * 10) / 10) })) }}
              aria-label={t('Use the preview’s time for {field}', { field: f.label })}>{t('Use preview time')}</Button>}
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
