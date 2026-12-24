// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// One form for the server's settings: loads them, shows the fields it is given, keeps what changed, saves only that, and
// shows the server's refusal beside the field it names.
import { useEffect, useState, type ReactNode } from 'react'
import { t } from '../../../i18n'
import { toast } from '../../../ui/Toast'
import { changeSettings, getSettings, type Settings } from '../../api/client.generated'
import { Failed } from '../../api/http'
import { useChanges } from '../../events'
import { focusInvalid, useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, PageHead, SaveBar, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { FieldRow } from './FieldRow'
import { changed, changeOf, fieldAt, fieldsOf, numberText, present, problemWith, savedOf, type Draft, type FieldSpec, type Problem, type SectionSpec } from './model'
import { useHashTarget } from './useHashTarget'
import { useLeaveGuard } from './useLeaveGuard'
import './form.css'

function words(p: Problem): string {
  switch (p.code) {
    case 'number': return t('Type a number.')
    case 'range': return t('Type a number from {min} to {max}.', { min: p.min, max: p.max })
    case 'zeroOr': return t('Type 0 for no limit, or a number from {min} to {max}.', { min: p.min, max: p.max })
    case 'long': return t('That is too long: {max} characters at most.', { max: p.max })
    case 'many': return t('Too many lines: {max} at most.', { max: p.max })
  }
}

type Props = {
  title: string
  desc?: ReactNode
  actions?: ReactNode
  sections: SectionSpec[]
  /** What saves itself, below the form. */
  children?: ReactNode
  /** What was saved, for the parts below that go by it. */
  onSettings?: (s: Settings) => void
}

export function SettingsForm({ title, desc, actions, sections, children, onSettings }: Props) {
  const { http } = useSession()
  const { value: saved, failed, reload, set } = useReload(() => getSettings(http))
  useChanges(['server'], reload)
  const [draft, setDraft] = useState<Draft>({})
  const [problems, setProblems] = useState<Record<string, string>>({})
  const [failure, setFailure] = useState('')
  const [busy, setBusy] = useState(false)
  const [form, setForm] = useState<HTMLFormElement | null>(null)
  const fields = fieldsOf(sections)
  const byId = new Map(fields.map((f) => [f.id, f]))
  const dirty = !!saved && fields.some((f) => changed(f, savedOf(f, saved), draft[f.id]))
  useLeaveGuard(dirty)
  useHashTarget(!!saved)
  useEffect(() => { if (saved) onSettings?.(saved) }, [saved]) // eslint-disable-line react-hooks/exhaustive-deps

  const head = <PageHead title={title} desc={desc} actions={actions} />
  if (!saved) return <>{head}{failed ? <LoadFailed what={title} why={why(failed)} retry={reload} /> : <Spinner />}</>

  const get = (id: string): unknown => {
    const f = byId.get(id)
    if (!f) return undefined
    const was = savedOf(f, saved)
    if (f.kind === 'secret') return draft[id]
    if (draft[id] !== undefined) return draft[id]
    if (f.kind === 'number') return numberText(f, was)
    return f.kind === 'choice' && f.numeric ? String(was ?? '') : was
  }
  const put = (f: FieldSpec, v: unknown) => {
    setDraft((d) => {
      const next = { ...d, [f.id]: v }
      // Back to what is saved: nothing to keep.
      if (!changed(f, savedOf(f, saved), v)) delete next[f.id]
      return next
    })
    setProblems((p) => { const { [f.id]: _, ...rest } = p; return rest })
    setFailure('')
  }
  const discard = () => { setDraft({}); setProblems({}); setFailure('') }
  const shown = (f: FieldSpec) => present(f, saved) && (!f.showIf || f.showIf(get))

  const save = async () => {
    if (busy || !dirty) return
    const found: Record<string, string> = {}
    for (const f of fields) {
      const edit = draft[f.id]
      if (edit === undefined || !shown(f)) continue
      const p = problemWith(f, edit)
      if (p) found[f.id] = words(p)
    }
    setProblems(found)
    setFailure('')
    if (Object.keys(found).length) { focusInvalid(form); return }
    setBusy(true)
    try {
      const now = await changeSettings(http, changeOf(fields, saved, draft))
      set(now)
      setDraft({})
      toast(t('Settings saved'))
    } catch (e) {
      const f = e instanceof Failed ? fieldAt(fields, e.field) : undefined
      if (f && shown(f)) { setProblems({ [f.id]: why(e) }); focusInvalid(form) } else setFailure(why(e))
    } finally {
      setBusy(false)
    }
  }

  const rows = (list: FieldSpec[]) => list.filter(shown).map((f) => (
    <FieldRow key={f.id} field={f} note={f.note?.(saved)} saved={savedOf(f, saved)} value={get(f.id)} get={get} error={problems[f.id]} set={(v) => put(f, v)} />
  ))

  return (
    <>
      {head}
      <form ref={setForm} className="sf-form" noValidate onSubmit={(e) => { e.preventDefault(); void save() }}>
        {sections.map((s) => {
          const main = rows(s.fields), more = rows(s.more ?? [])
          if (!main.length && !more.length) return null
          return (
            <Section key={s.id} id={s.id} title={s.title?.()} desc={s.desc?.()}>
              {main}
              {more.length > 0 && (
                <details className="sf-more" open={(s.more ?? []).some((f) => problems[f.id]) || undefined}>
                  <summary>{s.moreTitle?.() ?? t('Advanced')}</summary>
                  {more}
                </details>
              )}
            </Section>
          )
        })}
        {failure && <div className="error" role="alert">{failure}</div>}
        {/* Enter saves. */}
        <button type="submit" hidden aria-hidden="true" tabIndex={-1} />
        <SaveBar dirty={dirty} busy={busy} save={() => void save()} discard={discard} />
      </form>
      {children}
    </>
  )
}
