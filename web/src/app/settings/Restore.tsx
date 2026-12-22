// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useRef, useState, type FormEvent, type ReactNode } from 'react'
import { t, tn, tx } from '../../i18n'
import { fileSizeText } from '../../sizeText'
import { Button } from '../../ui/Button'
import { Field, Input } from '../../ui/Field'
import { Notice } from '../../ui/Notice'
import { ask, Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { cancelRestore, LIMITS, startRestore, undoRestore, type BackupInspection, type BackupView } from '../api/client.generated'
import { BASE, Failed, noteRefusal } from '../api/http'
import { useFormState } from '../forms'
import { Restarting, useInstance } from '../restart'
import { pickFile } from '../screens/files'
import { useSession } from '../session'
import { Bar, Section } from '../ui/parts'
import { why } from '../words'
import { JobProgress, Parts, whenText } from './Backup'
import { lacking, percent } from './backupModel'

// Bringing a backup back: one of the server's or a file, checked from end to end before anything changes, then what's in it,
// and only then the restore. And undoing the last one.

const WORD = 'RESTORE'

/** Sends a file as it is, saying how far it is, which fetch can't. The answer is the name the server gave it. */
function upload(file: File, signal: AbortSignal, sent: (bytes: number) => void): Promise<string> {
  return new Promise((done, fail) => {
    const x = new XMLHttpRequest()
    x.open('POST', BASE + '/backup/restore/upload')
    x.setRequestHeader('Content-Type', 'application/zip')
    x.setRequestHeader('Accept', 'application/json')
    x.upload.onprogress = (e) => sent(e.loaded)
    x.onerror = () => fail(new Failed('unreachable', 0, ''))
    x.onabort = () => fail(new Failed('stopped', 0, t('The upload was stopped.')))
    x.onload = () => {
      let said: { file?: string; code?: string; detail?: string; title?: string } = {}
      try { said = JSON.parse(x.responseText) } catch { /* not the server's own answer */ }
      if (x.status === 201 && said.file) done(said.file)
      else noteRefusal(x.status, said.code), fail(new Failed(said.code ?? 'unknown', x.status, said.detail ?? said.title ?? ''))
    }
    signal.addEventListener('abort', () => x.abort())
    x.send(file)
  })
}

export function Restore({ view, changed, check, asked }: { view: BackupView; asked: boolean; changed: () => void; check: (file: string, password?: string) => Promise<void> }) {
  const { http } = useSession()
  const instance = useInstance()
  const [sending, setSending] = useState<{ sent: number; size: number } | null>(null)
  const [failure, setFailure] = useState('')
  const stop = useRef<AbortController | null>(null)
  useEffect(() => () => stop.current?.abort(), [])
  const { job, inspection } = view
  const mine = job.kind === 'inspect' || job.kind === 'restore'

  const choose = async () => {
    const file = await pickFile(['.zip', 'application/zip'])
    if (!file) return
    setFailure('')
    setSending({ sent: 0, size: file.size })
    stop.current = new AbortController()
    try {
      const name = await upload(file, stop.current.signal, (sent) => setSending({ sent, size: file.size }))
      await check(name)
    } catch (e) { setFailure(why(e)) } finally { setSending(null) }
  }
  const takeBack = async () => {
    try { await cancelRestore(http); changed(); toast(t('The restore was cancelled')) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }

  if (job.restarting) return <Section id="restore" title={t('Restore a backup')}><Restarting before={instance} to="/" words={t('The server is starting again to bring your data in. Everyone signs in again afterwards.')} /></Section>
  return (
    <Section id="restore" title={t('Restore a backup')} desc={t('Bring back a backup from this server or from a file. Every file in it is checked before anything changes, and one that doesn’t pass is refused.')}>
      {view.pending && (
        <Notice tone="warn" title={t('A restore is waiting')} action={<Button onClick={() => void takeBack()}>{t('Cancel it')}</Button>}>{t('It happens the next time this server starts.')}</Notice>
      )}
      {sending ? (
        <div className="app-pad">
          <p role="status">{t('Uploading the backup')}</p>
          <Bar value={percent(sending.sent, sending.size)} label={t('Uploading the backup')} />
          <p className="muted">{t('{done} of {total}. Stay on this page until it’s done.', { done: fileSizeText(sending.sent), total: fileSizeText(sending.size) })}</p>
          <div className="app-actions"><Button onClick={() => stop.current?.abort()}>{t('Stop')}</Button></div>
        </div>
      ) : job.running && mine ? <JobProgress job={job} changed={changed} /> : (
        <div className="app-pad">
          <Button disabled={job.running} onClick={() => void choose()}>{t('Choose a backup file')}</Button>
          {view.files.length > 0 && <p className="muted">{t('Or press Restore beside one of the backups on this server.')}</p>}
        </div>
      )}
      {failure && <div className="error" role="alert">{failure}</div>}
      {!job.running && !sending && mine && (job.needsPassword && job.file
        ? <Unlock key={job.file} file={job.file} check={check} />
        : job.error && <Notice tone="danger" title={job.refused ? t('This backup was refused, and nothing was changed') : t('That didn’t work, and nothing was changed')}>{job.error}</Notice>)}
      {inspection && !job.running && !sending && <Inspected key={inspection.name + inspection.createdAt} found={inspection} asked={asked} changed={changed} />}
    </Section>
  )
}

/** A sealed backup asks for its own password. */
function Unlock({ file, check }: { file: string; check: (file: string, password?: string) => Promise<void> }) {
  const [password, setPassword] = useState('')
  const [busy, setBusy] = useState(false)
  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (busy || !password) return
    setBusy(true)
    await check(file, password)
    setBusy(false)
  }
  return (
    <form className="ui-dialog-form app-pad" noValidate onSubmit={(e) => void submit(e)}>
      <Field label={t('The backup’s password')} hint={t('This backup is sealed with a password: the one typed when it was made, not yours for signing in.')}>
        <Input type="password" autoComplete="off" maxLength={LIMITS.BackupInspect.password.maxLength} value={password} onChange={(e) => setPassword(e.target.value)} />
      </Field>
      <div className="app-actions"><Button type="submit" variant="primary" busy={busy} disabled={!password}>{t('Open it')}</Button></div>
    </form>
  )
}

const MOST = 50
function Block({ title, items, children }: { title: string; items: ReactNode[]; children?: ReactNode }) {
  if (!items.length) return null
  return (
    <>
      <h3>{title}</h3>
      <ul>{items.slice(0, MOST).map((x, i) => <li key={i} dir="auto">{x}</li>)}</ul>
      {items.length > MOST && <p>{tn('…and {count} more.', '…and {count} more.', items.length - MOST)}</p>}
      {children}
    </>
  )
}

/** What a checked backup holds and would do, and the way on. */
function Inspected({ found, asked, changed }: { found: BackupInspection; asked: boolean; changed: () => void }) {
  const [chosen, setChosen] = useState(() => new Set(found.parts.map((p) => p.id)))
  const [asking, setAsking] = useState(false)
  const heading = useRef<HTMLHeadingElement>(null)
  useEffect(() => { if (asked) heading.current?.focus() }, []) // eslint-disable-line react-hooks/exhaustive-deps
  const lacks = lacking(found.parts, chosen)
  const holds = (id: string) => {
    const p = found.parts.find((x) => x.id === id)
    return p ? [p.rows ? tn('{count} entry', '{count} entries', p.rows) : '', p.files ? `${tn('{count} file', '{count} files', p.files)}, ${fileSizeText(p.bytes)}` : ''].filter(Boolean).join(', ') : ''
  }
  return (
    <div className="set-prose">
      <h3 ref={heading} tabIndex={-1}>{t('What’s in it')}</h3>
      <p>{t('A backup from {date}, made by version {version}.', { date: whenText(found.createdAt), version: found.serverVersion })} {found.protected && t('It’s sealed with a password.')} {t('Every file in it checked out.')}</p>
      <Parts parts={found.parts} chosen={chosen} choose={setChosen} label={t('What to bring back')} more={holds} />
      {lacks.length > 0 && <Notice tone="warn">{t('Some of what you’ve chosen needs parts that are left out.')}</Notice>}
      <p>{t('Anything you untick stays as it is on this server now, unless it depends on something you’re replacing.')}</p>
      {chosen.has('users') && <Block title={t('Who can sign in afterwards')} items={found.accounts.map((a) => <><b>{a.name}</b>{a.admin && ' ' + t('(administrator)')}</>)}>
        <p>{t('These replace the accounts here, with the passwords they had. If you don’t recognise an administrator here, stop: whoever made this backup could sign in.')}</p>
      </Block>}
      {chosen.has('library') && <Block title={t('Folders the server will use')} items={found.libraries.map((l) => <><b>{l.name}</b>: <bdi className="app-path">{l.folders.join(', ') || t('no folders')}</bdi></>)} />}
      <Block title={t('Addresses it would contact')} items={found.addresses} />
      <Block title={t('Left out, on purpose')} items={found.dropped} />
      <Block title={t('Metadata files changed by hand')} items={found.handEdited} />
      <Block title={t('Problems in those files')} items={found.problems} />
      <Block title={t('What happens to sign-ins, keys and modules')} items={found.notes} />
      <p>{t('Unpacking it takes {size} of free space.', { size: fileSizeText(found.needed) })}</p>
      <Button variant="danger" disabled={!chosen.size || lacks.length > 0} onClick={() => setAsking(true)}>{t('Restore this backup')}</Button>
      {asking && <Agree parts={[...chosen]} found={found} close={() => setAsking(false)} changed={changed} />}
    </div>
  )
}

function Agree({ parts, found, close, changed }: { parts: string[]; found: BackupInspection; close: () => void; changed: () => void }) {
  const { http } = useSession()
  const [word, setWord] = useState('')
  const f = useFormState<'confirm'>()
  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (f.busy || word !== WORD) return
    void f.send(['confirm'], async () => { await startRestore(http, { confirm: word, parts }); close(); changed() })
  }
  return (
    <Dialog title={t('Restore this backup?')} size="sm" onClose={close} description={t('What you chose is replaced with the backup from {date}. The server starts again, anything playing stops, and everyone signs in again. What’s here now is moved to a safety copy first, so this can be undone.', { date: whenText(found.createdAt) })}>
      <form ref={f.form} className="ui-dialog-form" noValidate onSubmit={submit}>
        <Field label={t('Type {word} to confirm', { word: WORD })} error={f.problems.confirm}>
          <Input autoComplete="off" spellCheck={false} maxLength={LIMITS.BackupRestoreStart.confirm.maxLength} value={word} onChange={(e) => setWord(e.target.value)} />
        </Field>
        {f.failure && <div className="error" role="alert">{f.failure}</div>}
        <div className="actions app-actions">
          <Button variant="ghost" onClick={close}>{t('Cancel')}</Button>
          <Button type="submit" variant="danger" busy={f.busy} disabled={word !== WORD}>{t('Restore')}</Button>
        </div>
      </form>
    </Dialog>
  )
}

/** How the last restore went, and the way back from it. */
export function LastRestore({ view }: { view: BackupView }) {
  const { http } = useSession()
  const instance = useInstance()
  const [undoing, setUndoing] = useState(false)
  const last = view.last
  const copy = view.safety[0]
  if (!last && !copy) return null
  const undo = async () => {
    if (!await ask({ title: t('Undo the last restore?'), body: t('What it replaced is put back, and what was added since goes with what the restore brought. That’s kept as a safety copy, so this can be undone too. The server starts again, and everyone signs in again.'), confirm: t('Undo'), cancel: t('Keep things as they are'), danger: true })) return
    try { await undoRestore(http, { copy: copy.name }); setUndoing(true) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <Section title={t('The last restore')}>
      {last && (last.ok
        ? <Notice tone="ok" title={last.mode === 'restore' ? t('Restored') : t('Put back as it was')}>{whenText(last.at)}{last.name && <> · <bdi>{last.name}</bdi></>}{last.notes.length > 0 && <ul>{last.notes.map((n) => <li key={n} dir="auto">{tx(n)}</li>)}</ul>}</Notice>
        : <Notice tone="danger" title={t('The last restore didn’t work')}>{last.error}</Notice>)}
      {undoing ? <Restarting before={instance} to="/" words={t('The server is starting again to put things back.')} /> : copy && (
        <div className="app-pad">
          <p>{t('A safety copy from {date} holds what the last restore replaced.', { date: whenText(copy.at) })}</p>
          <Button onClick={() => void undo()}>{t('Undo the last restore')}</Button>
        </div>
      )}
    </Section>
  )
}
