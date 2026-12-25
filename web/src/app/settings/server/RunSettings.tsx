// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Turning library transcoding on and off, and how conversions share this computer with viewers.
import { useState } from 'react'
import { t } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { Input, Select, Switch } from '../../../ui/Field'
import { ask } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import { LIMITS, setConversionSettings, type ConversionSettings, type ConversionSettingsChange } from '../../api/client.generated'
import { focusInvalid, wrongField } from '../../forms'
import { useSession } from '../../session'
import { Row, SaveBar, Section } from '../../ui/parts'
import { why } from '../../words'
import { useLeaveGuard } from '../form'
import './server.css'

export function TurnOn({ onChange }: { onChange: (s: ConversionSettings) => void }) {
  const { http } = useSession()
  const [ok, setOk] = useState(false)
  const [busy, setBusy] = useState(false)
  const on = async () => {
    setBusy(true)
    try { onChange(await setConversionSettings(http, { enabled: true, acknowledged: true })) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  return (
    <Section id="conversion-run" title={t('Before you turn this on')} desc={t('Trying a file and checking a whole library work without it, and change nothing.')}>
      <p><b>{t('This can get in the way of people watching.')}</b></p>
      <ul>
        <li><b>{t('Processor.')}</b> {t('Converting a movie can keep every core busy for hours. Anyone watching at the same time may see stutters.')}</li>
        <li><b>{t('Disk.')}</b> {t('Each file needs room for a second copy while it converts.')}</li>
        <li><b>{t('Your files.')}</b> {t('This rewrites them. Each new file is checked before anything is replaced, and you choose whether the old one is kept, but a converted file is never better than its original.')}</li>
      </ul>
      <label className="srv-check"><input type="checkbox" checked={ok} onChange={(e) => setOk(e.target.checked)} /><span>{t('I understand how this affects streaming and my files.')}</span></label>
      <div className="srv-actions"><Button variant="primary" disabled={!ok} busy={busy} onClick={() => void on()}>{t('Turn on library transcoding')}</Button></div>
    </Section>
  )
}

type Numbers = 'maxJobs' | 'threads' | 'hoursFrom' | 'hoursTo' | 'minFreeGb' | 'settleSeconds'
type Draft = ConversionSettingsChange

export function RunSettings({ settings, cores, onChange }: { settings: ConversionSettings; cores: number; onChange: (s: ConversionSettings) => void }) {
  const { http } = useSession()
  const [draft, setDraft] = useState<Draft>({})
  const [problem, setProblem] = useState<Partial<Record<string, string>>>({})
  const [failure, setFailure] = useState('')
  const [busy, setBusy] = useState(false)
  const [form, setForm] = useState<HTMLFormElement | null>(null)
  const now = { ...settings, ...draft }
  const dirty = (Object.keys(draft) as (keyof Draft)[]).some((k) => draft[k] !== settings[k])
  useLeaveGuard(dirty)
  const set = (patch: Draft) => { setDraft((d) => ({ ...d, ...patch })); setProblem({}) }
  const save = async () => {
    const found: Record<string, string> = {}
    for (const [k, l] of Object.entries(LIMITS.ConversionSettingsChange)) {
      const v = draft[k as Numbers]
      if (v !== undefined && !(Number.isInteger(v) && v >= l.minimum && v <= l.maximum)) found[k] = t('Type a number from {min} to {max}.', { min: l.minimum, max: l.maximum })
    }
    setProblem(found); setFailure('')
    if (Object.keys(found).length) { focusInvalid(form); return }
    setBusy(true)
    try { onChange(await setConversionSettings(http, draft)); setDraft({}); toast(t('Saved. This applies straight away.')) } catch (e) {
      const f = wrongField(e)
      if (f) setProblem({ [f]: why(e) })
      else setFailure(why(e))
    } finally { setBusy(false) }
  }
  const off = async () => {
    if (!await ask({ title: t('Turn off library transcoding?'), body: t('Anything converting now carries on to the end or until you cancel it. Nothing new can start. Kept originals stay where they are.'), confirm: t('Turn off') })) return
    try { onChange(await setConversionSettings(http, { enabled: false })) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const number = (name: Numbers, label: string) => (
    <>
      <Input type="number" aria-label={label} value={Number.isNaN(now[name]) ? '' : now[name]} min={LIMITS.ConversionSettingsChange[name].minimum} max={LIMITS.ConversionSettingsChange[name].maximum}
        aria-invalid={problem[name] ? true : undefined} onChange={(e) => set({ [name]: e.target.value === '' ? NaN : Number(e.target.value) })} />
      {problem[name] && <span className="ui-field-error" role="alert">{problem[name]}</span>}
    </>
  )
  const toggle = (name: 'lowPriority' | 'pauseWhileStreaming' | 'hoursOn' | 'useHardware', label: string, desc: string) => (
    <Row label={label} desc={desc}><Switch label={label} checked={now[name]} onChange={(v) => set({ [name]: v })} /></Row>
  )
  const share = [Math.max(1, Math.floor(cores / 4)), Math.max(1, Math.floor((cores * 3) / 4)), cores]
  const threads = [{ value: '0', label: t('Half of it (recommended)') }, ...[...new Set([...share, now.threads].filter((n) => n > 0))].sort((a, b) => a - b).map((n) => ({ value: String(n), label: t('{n} of {cores} threads', { n, cores }) }))]
  return (
    <form ref={setForm} noValidate onSubmit={(e) => { e.preventDefault(); if (dirty && !busy) void save() }}>
      <Section id="conversion-run" title={t('How it runs on this server')} desc={t('Converting competes with people watching. These keep it out of their way.')} actions={<Button variant="ghost" size="sm" onClick={() => void off()}>{t('Turn off')}</Button>}>
        <Row label={t('Files at the same time')}>{number('maxJobs', t('Files at the same time'))}</Row>
        <Row label={t('Processor to use')}><Select value={String(now.threads)} options={threads} onChange={(e) => set({ threads: Number(e.target.value) })} /></Row>
        {toggle('lowPriority', t('Low priority'), t('Anything else on the computer goes first.'))}
        {toggle('pauseWhileStreaming', t('Stop while someone is playing'), t('Carries on once they finish.'))}
        {toggle('useHardware', t('Use the graphics chip'), t('Where it has a working encoder.'))}
        {toggle('hoursOn', t('Only at certain hours'), t('By the server’s clock.'))}
        {now.hoursOn && <><Row label={t('From (hour)')}>{number('hoursFrom', t('From (hour)'))}</Row><Row label={t('To (hour)')}>{number('hoursTo', t('To (hour)'))}</Row></>}
        <Row label={t('Room to leave on a drive (GB)')}>{number('minFreeGb', t('Room to leave on a drive (GB)'))}</Row>
        <Row label={t('Wait before converting a new file (seconds)')} desc={t('It is left alone until it hasn’t changed for this long.')}>{number('settleSeconds', t('Wait before converting a new file (seconds)'))}</Row>
      </Section>
      {failure && <div className="error" role="alert">{failure}</div>}
      <SaveBar dirty={dirty} busy={busy} save={() => void save()} discard={() => { setDraft({}); setProblem({}); setFailure('') }} />
    </form>
  )
}
