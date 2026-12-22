// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The connection to a separately installed transcode manager. A new address or key asks for the password (the server
// says so, and the app asks).
import { useState, type FormEvent } from 'react'
import { t } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { Field, Input, Select, Switch } from '../../../ui/Field'
import { ask } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import {
  getTranscodeManager, LIMITS, listLibraries, sendToTranscodeManager, setTranscodeManager, testTranscodeManager,
  type TranscodeManager as Saved, type TranscodeManagerLook, type TranscodeManagerMapping,
} from '../../api/client.generated'
import { useReload, wrongField } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, Row, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { useLeaveGuard } from '../form'
import './server.css'

export function TranscodeManager() {
  const { http } = useSession()
  const saved = useReload(() => getTranscodeManager(http))
  if (!saved.value) return <Section id="conversion-manager" title={t('Transcode manager')}>{saved.failed ? <LoadFailed what={t('Transcode manager')} why={why(saved.failed)} retry={saved.reload} /> : <Spinner />}</Section>
  return <Connection saved={saved.value} onSaved={saved.set} />
}

function Connection({ saved, onSaved }: { saved: Saved; onSaved: (s: Saved) => void }) {
  const { http } = useSession()
  const libraries = useReload(() => listLibraries(http))
  const [url, setUrl] = useState(saved.url)
  const [key, setKey] = useState('')
  const [enabled, setEnabled] = useState(saved.enabled)
  const [mappings, setMappings] = useState<TranscodeManagerMapping[]>(saved.mappings)
  const [look, setLook] = useState<TranscodeManagerLook | null>(null)
  const [busy, setBusy] = useState('')
  const [problem, setProblem] = useState<{ url?: string; key?: string; all?: string }>({})
  const dirty = url !== saved.url || key !== '' || enabled !== saved.enabled || JSON.stringify(mappings) !== JSON.stringify(saved.mappings)
  useLeaveGuard(dirty)
  const run = async (what: string, work: () => Promise<void>) => {
    setBusy(what); setProblem({})
    try { await work() } catch (e) {
      const f = wrongField(e)
      setProblem(f === 'url' ? { url: why(e) } : f === 'apiKey' ? { key: why(e) } : { all: why(e) })
    } finally { setBusy('') }
  }
  const test = () => run('test', async () => setLook(await testTranscodeManager(http, { url: url.trim() || undefined, apiKey: key || undefined })))
  const adopt = (s: Saved) => { onSaved(s); setUrl(s.url); setEnabled(s.enabled); setMappings(s.mappings); setKey('') }
  const save = (e?: FormEvent) => {
    e?.preventDefault()
    void run('save', async () => { adopt(await setTranscodeManager(http, { enabled, url: url.trim(), mappings, apiKey: key || undefined })); toast(t('Saved')) })
  }
  const forget = async () => {
    if (!await ask({ title: t('Forget the saved key?'), confirm: t('Forget it'), danger: true })) return
    void run('forget', async () => adopt(await setTranscodeManager(http, { enabled: saved.enabled, url: saved.url, mappings: saved.mappings, clearKey: true })))
  }
  // The contract counts these libraries in numbers.
  const mapOf = (id: number): TranscodeManagerMapping => mappings.find((m) => m.libraryId === id) ?? { libraryId: id, managerId: '', from: '', to: '' }
  const setMap = (id: number, patch: Partial<TranscodeManagerMapping>) => {
    const next = { ...mapOf(id), ...patch }
    const rest = mappings.filter((m) => m.libraryId !== id)
    setMappings(mappings.some((m) => m.libraryId === id) ? mappings.map((m) => (m.libraryId === id ? next : m)) : [...rest, next])
  }
  const send = (libraryId: number) => run('send' + libraryId, async () => toast((await sendToTranscodeManager(http, { libraryId, items: [] })).message))
  const L = LIMITS.TranscodeManagerSave
  return (
    <Section id="conversion-manager" title={t('Transcode manager')} desc={t('A connection to a separately installed conversion server, which can do this work instead.')}>
      <form className="srv-form" noValidate onSubmit={save}>
        <Row label={t('Use it')}><Switch label={t('Use the transcode manager')} checked={enabled} onChange={setEnabled} /></Row>
        <Field label={t('Address')} error={problem.url}><Input type="url" value={url} maxLength={L.url.maxLength} onChange={(e) => setUrl(e.target.value)} spellCheck={false} /></Field>
        <Field label={t('Key')} error={problem.key} hint={saved.keySet ? t('A key is saved. A new address forgets it unless you type one.') : t('Only if it asks for one.')}>
          <Input type="password" value={key} maxLength={L.apiKey.maxLength} onChange={(e) => setKey(e.target.value)} autoComplete="new-password" />
        </Field>
        <div className="srv-actions">
          <Button busy={busy === 'test'} onClick={() => void test()}>{t('Test the connection')}</Button>
          <Button type="submit" variant="primary" busy={busy === 'save'} disabled={!dirty}>{t('Save the connection')}</Button>
          {saved.keySet && <Button variant="ghost" busy={busy === 'forget'} onClick={() => void forget()}>{t('Forget the saved key')}</Button>}
        </div>
        {problem.all && <p className="set-note bad" role="alert">{problem.all}</p>}
        <div role="status">
          {look && (look.ok ? (
            <>
              <p className="set-note ok">{t('It answered.')} {[look.version, look.status].filter(Boolean).join(' · ')}</p>
              <ul className="srv-list">
                {look.nodes.map((n) => <li key={n.id}><b>{n.name}</b><span className="srv-muted">{n.paused ? t('Paused') : n.workers.filter((w) => w.file).map((w) => `${w.file.split(/[\\/]/).pop()} (${Math.round(w.percent)}%)`).join(', ') || t('Nothing to do')}</span></li>)}
              </ul>
            </>
          ) : <p className="set-note bad">{look.error || t('It didn’t answer.')}</p>)}
        </div>
        {(libraries.value?.libraries ?? []).map((l) => {
          const id = Number(l.id)
          if (!Number.isInteger(id)) return null
          const m = mapOf(id)
          const known = look?.libraries ?? []
          return (
            <fieldset key={l.id} className="srv-form">
              <legend>{l.name}</legend>
              <Field label={t('Its library there')} hint={known.length ? undefined : t('Test the connection to list them.')}>
                <Select value={m.managerId} onChange={(e) => setMap(id, { managerId: e.target.value })}
                  options={[{ value: '', label: t('None') }, ...known.map((k) => ({ value: k.id, label: k.name })), ...(m.managerId && !known.some((k) => k.id === m.managerId) ? [{ value: m.managerId, label: m.managerId }] : [])]} />
              </Field>
              <Field label={t('The folder here')}><Input value={m.from} maxLength={2048} onChange={(e) => setMap(id, { from: e.target.value })} /></Field>
              <Field label={t('What it calls that folder')}><Input value={m.to} maxLength={2048} onChange={(e) => setMap(id, { to: e.target.value })} /></Field>
              {saved.enabled && saved.mappings.some((x) => x.libraryId === id && x.managerId) && <div><Button size="sm" busy={busy === 'send' + id} disabled={dirty} onClick={() => void send(id)}>{t('Ask it to look through this library')}</Button></div>}
            </fieldset>
          )
        })}
      </form>
    </Section>
  )
}
