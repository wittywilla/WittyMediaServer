// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState, type FormEvent } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input } from '../../ui/Field'
import { getBackup, inspectBackup, LIMITS, startRestore, type BackupInspection, type BackupView } from '../api/client.generated'
import { Failed } from '../api/http'
import { useInstance, Restarting, useWhile } from '../restart'
import { pickFile } from '../screens/files'
import { useSession } from '../session'
import { lacking } from '../settings/backupModel.ts'
import { Bar, Tick } from '../ui/parts'
import { why } from '../words'

// Restoring a backup onto a server that has no account yet. It is for whoever may make the first account: at the
// server's own computer, or with the setup code, which the server asks for when it wants it.

const WORD = 'RESTORE'

export function RestoreStep() {
  const { http } = useSession()
  const instance = useInstance()
  const [code, setCode] = useState('')
  const [needCode, setNeedCode] = useState(false)
  const [view, setView] = useState<BackupView | null>(null)
  const [file, setFile] = useState('')
  const [password, setPassword] = useState('')
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const options = () => (code.trim() ? { headers: { 'X-Setup-Code': code.trim() } } : {})
  const job = view?.job

  const failed = (e: unknown) => {
    if (e instanceof Failed && e.code === 'setup_code') { setNeedCode(true); setFailure(code ? t('That setup code isn’t right. Check it and type it again.') : t('Type the setup code, which the server prints when it starts.')) }
    else setFailure(why(e))
  }
  const look = async () => setView(await getBackup(http, options()))
  useWhile(!!job?.running && !job.restarting, 1000, () => { look().catch(failed) })
  const run = async (work: () => Promise<void>) => {
    setBusy(true)
    setFailure('')
    try { await work() } catch (e) { failed(e) }
    setBusy(false)
  }
  const check = async (name: string) => {
    await inspectBackup(http, { file: name, ...(password ? { password } : {}) }, options())
    await look()
  }
  const choose = async () => {
    const chosen = await pickFile(['.zip', 'application/zip'])
    if (!chosen) return
    await run(async () => {
      const sent = await (await http.upload('POST', '/backup/restore/upload', chosen, 'application/zip', options())).json() as { file: string }
      setFile(sent.file)
      await check(sent.file)
    })
  }

  if (job?.restarting) return <Restarting before={instance} words={t('The server is restarting with your backup.')} to="/" />
  return (
    <div className="su-restore">
      <p>{t('Bring back the accounts, libraries and settings from a backup file. Nothing changes until you have seen what is in it.')}</p>
      {needCode && <Field label={t('Setup code')}><Input className="mono" value={code} onChange={(e) => setCode(e.target.value)} autoComplete="off" autoCapitalize="characters" spellCheck={false} /></Field>}
      <Button busy={busy} disabled={job?.running} onClick={() => void choose()}>{t('Choose a backup file')}</Button>
      {job?.running && <div role="status"><p>{job.phase}</p><Bar value={job.total ? (job.done / job.total) * 100 : undefined} label={t('How far the check is')} /></div>}
      {job?.needsPassword && (
        <form onSubmit={(e) => { e.preventDefault(); void run(() => check(file)) }}>
          <Field label={t('The backup’s password')}><Input type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="off" /></Field>
          <Button type="submit" busy={busy} disabled={!password}>{t('Open it')}</Button>
        </form>
      )}
      {job?.error && <div className="error" role="alert">{job.error}</div>}
      {failure && <div className="error" role="alert">{failure}</div>}
      {view?.inspection && !job?.running && <Found key={view.inspection.name} found={view.inspection} start={(parts) => run(async () => { await startRestore(http, { confirm: WORD, parts }, options()); await look() })} busy={busy} />}
    </div>
  )
}

function Found({ found, start, busy }: { found: BackupInspection; start: (parts: string[]) => Promise<void>; busy: boolean }) {
  const [chosen, setChosen] = useState(() => new Set(found.parts.map((p) => p.id)))
  const [word, setWord] = useState('')
  const submit = (e: FormEvent) => { e.preventDefault(); if (word === WORD) void start([...chosen]) }
  const lacks = lacking(found.parts, chosen)
  const list = (title: string, items: string[]) => !!items.length && <><h3>{title}</h3><ul>{items.map((x, i) => <li key={i}><bdi>{x}</bdi></li>)}</ul></>
  return (
    <form onSubmit={submit}>
      <h2 role="status">{t('What’s in it')}</h2>
      {found.parts.map((p) => <Tick key={p.id} checked={chosen.has(p.id)} title={p.label} text={p.description}
        onChange={(on) => setChosen((c) => { const n = new Set(c); if (on) n.add(p.id); else n.delete(p.id); return n })} />)}
      {lacks.length > 0 && <p className="error" role="alert">{t('Some of what you’ve chosen needs parts that are left out.')}</p>}
      {list(t('Who can sign in afterwards'), found.accounts.map((a) => (a.admin ? t('{name} (administrator)', { name: a.name }) : a.name)))}
      {list(t('Folders the server will use'), found.libraries.map((l) => `${l.name}: ${l.folders.join(', ')}`))}
      {list(t('Addresses it would contact'), found.addresses)}
      {list(t('Left out, on purpose'), found.dropped)}
      {list(t('Metadata files changed by hand'), found.handEdited)}
      {list(t('Problems in those files'), found.problems)}
      {list(t('What happens to sign-ins, keys and modules'), found.notes)}
      <p>{t('If you don’t recognise an administrator here, stop: whoever made this backup could sign in.')}</p>
      <Field label={t('Type {word} to confirm', { word: WORD })}><Input autoComplete="off" spellCheck={false} maxLength={LIMITS.BackupRestoreStart.confirm.maxLength} value={word} onChange={(e) => setWord(e.target.value)} /></Field>
      <Button type="submit" variant="danger" busy={busy} disabled={word !== WORD || !chosen.size || lacks.length > 0}>{t('Restore this backup')}</Button>
    </form>
  )
}
