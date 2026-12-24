// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useMemo, useState } from 'react'
import { t } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { Input, Select, Switch, Textarea } from '../../../ui/Field'
import { toast } from '../../../ui/Toast'
import { saveModuleSettings, type ModuleSettings, type ModuleSettingsScope } from '../../api/client.generated'
import { useSession } from '../../session'
import { Row, SaveBar, Section } from '../../ui/parts'
import { why } from '../../words'
import { changesOf, draftOf, formOf, type Draft, type Setting } from './schema.ts'
import './modules.css'

/** One scope of one module's settings, as a form. Saved all at once; the server checks every value. */
export function SettingsForm({ module, scope, title, saved, changed }: { module: string; scope: ModuleSettingsScope; title?: string; saved: ModuleSettings; changed: (now: ModuleSettings) => void }) {
  const { http } = useSession()
  const pages = useMemo(() => formOf(saved.page), [saved.page])
  const was = useMemo(() => draftOf(pages, saved.values as Record<string, unknown>), [pages, saved.values])
  const [edits, setEdits] = useState<Draft>({})
  const [clear, setClear] = useState<string[]>([])
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const now = { ...was, ...edits }
  const values = changesOf(pages, was, now, clear)
  const dirty = Object.keys(values).length > 0
  const discard = () => { setEdits({}); setClear([]); setFailure('') }
  const save = async () => {
    setBusy(true)
    setFailure('')
    try {
      changed(await saveModuleSettings(http, module, { values }, { scope }))
      discard()
      toast(t('Saved'))
    } catch (e) { setFailure(why(e)) }
    setBusy(false)
  }
  return (
    <form noValidate onSubmit={(e) => { e.preventDefault(); if (dirty && !busy) void save() }}>
      {pages.map((p) => (
        <div key={p.id}>
          {p.notes.map((n) => <p key={n.label} className="mod-note"><span><b>{n.label}</b> {n.text}</span></p>)}
          {p.groups.map((g) => (
            <Section key={g.title} title={g.title || (pages.length > 1 ? p.title : title)}>
              {g.rows.map((r) => (
                <Row key={r.key} label={r.title} desc={r.about} stack={r.control === 'text' || r.control === 'list' || r.control === 'secret'}>
                  <Field row={r} value={now[r.key]} set={saved.set.includes(r.key)} cleared={clear.includes(r.key)}
                    change={(v) => { setEdits((e) => ({ ...e, [r.key]: v })); setClear((c) => c.filter((k) => k !== r.key)) }}
                    takeAway={() => setClear((c) => [...c, r.key])} />
                </Row>
              ))}
            </Section>
          ))}
        </div>
      ))}
      {failure && <div className="error" role="alert">{failure}</div>}
      <SaveBar dirty={dirty} busy={busy} save={() => void save()} discard={discard} />
    </form>
  )
}

function Field({ row, value, set, cleared, change, takeAway }: { row: Setting; value: string | boolean; set: boolean; cleared: boolean; change: (v: string | boolean) => void; takeAway: () => void }) {
  if (row.control === 'switch') return <Switch label={row.title} checked={value === true} onChange={change} />
  const text = String(value)
  if (row.control === 'choice') return <Select aria-label={row.title} value={text} onChange={(e) => change(e.target.value)} options={row.options.map((o) => ({ value: String(o.value), label: o.label || t('Not set') }))} />
  if (row.control === 'number') return <Input type="number" aria-label={row.title} placeholder={t('Not set')} value={text} min={row.min} max={row.max} step={row.whole ? 1 : 'any'} onChange={(e) => change(e.target.value)} />
  if (row.control === 'list') return <Textarea aria-label={t('{label}, one on each line', { label: row.title })} rows={4} placeholder={t('Not set')} value={text} onChange={(e) => change(e.target.value)} />
  if (row.control === 'secret') return (
    <span className="mod-secret">
      <span className="muted" role="status">{cleared ? t('Taken away when you save') : set ? t('Set') : t('Not set')}</span>
      <Input type="password" autoComplete="off" aria-label={t('New {label}', { label: row.title })} value={text} maxLength={row.length} onChange={(e) => change(e.target.value)} />
      {set && !cleared && <Button size="sm" variant="ghost" onClick={takeAway}>{t('Take it away')}</Button>}
    </span>
  )
  return <Input aria-label={row.title} placeholder={t('Not set')} value={text} maxLength={row.length} spellCheck={false} onChange={(e) => change(e.target.value)} />
}
