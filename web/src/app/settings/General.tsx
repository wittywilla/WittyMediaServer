// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useRef, useState } from 'react'
import { t } from '../../i18n'
import { Field, Input, Switch } from '../../ui/Field'
import { toast } from '../../ui/Toast'
import { changeSettings, getSettings, LIMITS, type Settings, type SettingsChange } from '../api/client.generated'
import { useChanges } from '../events'
import { focusInvalid, useReload, wrongField } from '../forms'
import { useSession } from '../session'
import { LoadFailed, PageHead, Row, SaveBar, Section, Spinner } from '../ui/parts'
import { why } from '../words'

// What the whole server is called, and who looks after the kids' accounts. Changes are kept with the save bar, as the old
// app does for settings that several fields make up.
export function General() {
  const { http, refresh } = useSession()
  const { value: saved, failed, reload } = useReload(() => getSettings(http))
  useChanges(['server'], reload)
  const [draft, setDraft] = useState<Settings | null>(null)
  const [problem, setProblem] = useState('')
  const [failure, setFailure] = useState('')
  const [busy, setBusy] = useState(false)
  const was = useRef<Settings | null>(null)
  const form = useRef<HTMLFormElement>(null)

  // What the server says replaces the draft, unless the person is in the middle of changing it.
  useEffect(() => {
    if (!saved) return
    const before = was.current
    was.current = saved
    setDraft((d) => (!d || !before || (d.serverName === before.serverName && d.adultsManageKids === before.adultsManageKids) ? saved : d))
  }, [saved])

  if (failed && !saved) return <LoadFailed what={t('Settings')} why={why(failed)} retry={reload} />
  if (!saved || !draft) return <Spinner />
  const dirty = draft.serverName !== saved.serverName || draft.adultsManageKids !== saved.adultsManageKids

  const save = async () => {
    setFailure('')
    if (!draft.serverName.trim()) { setProblem(t('Type a name for this server.')); focusInvalid(form.current); return }
    setProblem('')
    // Only what changed goes: the server keeps the rest as it is.
    const change: SettingsChange = {}
    if (draft.serverName.trim() !== saved.serverName) change.serverName = draft.serverName.trim()
    if (draft.adultsManageKids !== saved.adultsManageKids) change.adultsManageKids = draft.adultsManageKids
    setBusy(true)
    try {
      const now = await changeSettings(http, change)
      was.current = now
      setDraft(now)
      reload()
      await refresh()
      toast(t('Settings saved'))
    } catch (e) {
      if (wrongField(e) === 'serverName') setProblem(why(e)); else setFailure(why(e))
      focusInvalid(form.current)
    } finally {
      setBusy(false)
    }
  }

  return (
    // A form, so that Enter in the name saves it.
    <form ref={form} noValidate onSubmit={(e) => { e.preventDefault(); if (dirty && !busy) void save() }}>
      <PageHead title={t('General')} desc={t('What this server is called, and who looks after the kids’ accounts.')} />
      <Section>
        <div className="set-row stack">
          <Field label={t('Server name')} required hint={t('What everyone sees at the top of every page.')} error={problem}>
            <Input value={draft.serverName} maxLength={LIMITS.SettingsChange.serverName.maxLength} autoComplete="off" onChange={(e) => setDraft({ ...draft, serverName: e.target.value })} />
          </Field>
        </div>
        <Row label={t('Adults look after the kids’ accounts')} desc={t('Adults without limits can add, change and remove the kids’ accounts. Off, only administrators can.')}>
          <Switch label={t('Adults look after the kids’ accounts')} checked={draft.adultsManageKids} onChange={(v) => setDraft({ ...draft, adultsManageKids: v })} />
        </Row>
      </Section>
      {failure && <div className="error" role="alert">{failure}</div>}
      <SaveBar dirty={dirty} busy={busy} save={() => void save()} discard={() => { setDraft(saved); setProblem(''); setFailure('') }} />
    </form>
  )
}

// What this server is, as it says itself.
export function About() {
  const { server } = useSession()
  return (
    <>
      <PageHead title={t('About')} />
      <Section>
        <dl className="app-facts">
          <div><dt>{t('Server name')}</dt><dd>{server.name}</dd></div>
          <div><dt>{t('Version')}</dt><dd className="mono">{server.version ?? '–'}</dd></div>
          <div><dt>{t('API version')}</dt><dd className="mono">{server.api}</dd></div>
        </dl>
      </Section>
    </>
  )
}
