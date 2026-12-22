// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useMemo, useRef, useState, type FormEvent } from 'react'
import { date, num, t, tn, tx } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input, Select } from '../../ui/Field'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { cancelBackup, cancelRestore, getBackup, inspectBackup, LIMITS, startRestore, undoRestore, type BackupInspection, type BackupJob, type BackupPartContent, type BackupView } from '../api/client.generated'
import { BASE, Failed, type Http } from '../api/http'
import { useFormState, useReload } from '../forms'
import { useSession } from '../session'
import { Bar, LoadFailed, Section, Spinner } from '../ui/parts'
import { fileSize, why } from '../words'
import '../../pages/settings/backup.css'

// Bringing a backup back: choose a file, have it checked, see what's in it, choose what to take, agree. It's the same in
// Settings and in first-time setup, where there's no account yet and, from another computer, the setup code goes along.

const WORD = 'RESTORE'
const POLL_MS = 1000
/** How long the server may take to come back: it brings the data in as it starts. */
export const RESTORE_PATIENCE_MS = 300_000
export const when = (at: string) => date(at, { dateStyle: 'medium', timeStyle: 'short' })
export const restoreLate = () => t('The server hasn’t come back. Start it again by hand: the restore happens as it starts.')

/** The state of backups and the job going on, asked for again every second while one runs. */
export function useBackup(http: Http) {
  const state = useReload(() => getBackup(http))
  const running = !!state.value?.job.running
  const { reload } = state
  useEffect(() => {
    if (!running) return
    const look = () => { if (document.visibilityState === 'visible') reload() }
    const timer = window.setInterval(look, POLL_MS)
    document.addEventListener('visibilitychange', look)
    return () => { window.clearInterval(timer); document.removeEventListener('visibilitychange', look) }
  }, [running, reload])
  return state
}

export function JobProgress({ job, stop }: { job: BackupJob; stop?: () => void }) {
  return (
    <div className="bk-progress">
      <p className="bk-phase" role="status">{job.phase ? tx(job.phase) : t('Working…')}</p>
      <Bar value={job.total > 0 ? Math.min(100, (job.done / job.total) * 100) : undefined} label={job.phase ? tx(job.phase) : t('Working')} />
      {job.total > 0 && <p className="bk-quiet">{t('{done} of about {total}. You can leave this page while it runs.', { done: fileSize(job.done), total: fileSize(job.total) })}</p>}
      {stop && <div className="bk-actions"><Button onClick={stop}>{t('Stop')}</Button></div>}
    </div>
  )
}

type AnyPart = { id: string; label: string; description: string; needs: string[] }

/** Turning a part on brings what it needs; turning it off takes with it whatever needs it. */
function flip(parts: AnyPart[], chosen: ReadonlySet<string>, part: AnyPart, on: boolean): Set<string> {
  const next = new Set(chosen)
  if (on) { next.add(part.id); part.needs.filter((n) => parts.some((p) => p.id === n)).forEach((n) => next.add(n)) }
  else { next.delete(part.id); parts.filter((p) => p.needs.includes(part.id)).forEach((p) => next.delete(p.id)) }
  return next
}

export function PartChecks<P extends AnyPart>({ parts, chosen, choose, legend, size }: { parts: P[]; chosen: ReadonlySet<string>; choose: (s: Set<string>) => void; legend: string; size?: (p: P) => string | undefined }) {
  return (
    <fieldset className="bk-parts">
      <legend className="sr-only">{legend}</legend>
      {parts.map((p) => {
        const needs = p.needs.map((id) => parts.find((x) => x.id === id)).filter((x) => x !== undefined).map((x) => tx(x.label))
        return (
          <label key={p.id} className="bk-part">
            <input type="checkbox" checked={chosen.has(p.id)} onChange={(e) => choose(flip(parts, chosen, p, e.target.checked))} />
            <span className="bk-part-text">
              <span className="bk-part-head"><b>{tx(p.label)}</b><span className="bk-size">{size?.(p)}</span></span>
              <span className="bk-quiet">{tx(p.description)}{needs.length > 0 && ' ' + t('Needs {parts} too.', { parts: needs.join(t(' and ')) })}</span>
            </span>
          </label>
        )
      })}
    </fieldset>
  )
}

// What a part holds, in words: its entries and its files.
const holds = (p: BackupPartContent) => [
  p.rows ? tn('{count} entry', '{count} entries', p.rows) : '',
  p.files ? `${tn('{count} file', '{count} files', p.files)}, ${fileSize(p.bytes)}` : '',
].filter(Boolean).join(', ') || t('nothing in it')

// An upload shows how far along it is, which fetch can't.
function upload(file: File, setupCode: string | undefined, progress: (done: number) => void): Promise<string> {
  return new Promise((done, failed) => {
    const x = new XMLHttpRequest()
    x.open('POST', BASE + '/backup/restore/upload')
    if (setupCode) x.setRequestHeader('X-Setup-Code', setupCode)
    x.setRequestHeader('Content-Type', 'application/zip')
    x.upload.onprogress = (e) => progress(e.loaded)
    x.onerror = () => failed(new Error(t('The upload didn’t finish. Check the connection and try again.')))
    x.onload = () => {
      let said: { file?: string; code?: string; title?: string; detail?: string } | null = null
      try { said = JSON.parse(x.responseText) } catch { /* not JSON */ }
      if (x.status === 201 && said?.file) done(said.file)
      else failed(said?.code ? new Failed(said.code, x.status, said.detail ?? said.title ?? '') : new Error(t('The upload was refused.')))
    }
    x.send(file)
  })
}
const uploadWhy = (e: unknown) => (e instanceof Error && !(e instanceof Failed) ? e.message : why(e))

function ListBlock({ title, items, warn }: { title: string; items: string[]; warn?: boolean }) {
  if (!items.length) return null
  return (
    <div className={'bk-block' + (warn ? ' warn' : '')}>
      <h3>{title}</h3>
      <ul className="bk-list">{items.slice(0, 50).map((s) => <li key={s}>{s}</li>)}</ul>
      {items.length > 50 && <p className="bk-quiet">{t('…and {count} more.', { count: num(items.length - 50) })}</p>}
    </div>
  )
}

/** `started` is told once the server restarts to bring the data in. `initial` is a kept backup to check at once. */
export function RestoreFlow({ firstRun, initial, started }: { firstRun?: boolean; initial?: string; started: () => void }) {
  const session = useSession()
  const [setupCode, setSetupCode] = useState('')
  const http = useMemo<Http>(() => {
    if (!setupCode) return session.http
    const more = (options?: { headers?: Record<string, string> }) => ({ ...options, headers: { ...options?.headers, 'X-Setup-Code': setupCode } })
    return {
      json: (m, p, b, o) => session.http.json(m, p, b, more(o)),
      none: (m, p, b, o) => session.http.none(m, p, b, more(o)),
      raw: (m, p, b, o) => session.http.raw(m, p, b, more(o)),
      upload: (m, p, b, type, o) => session.http.upload(m, p, b, type, more(o)),
    }
  }, [session.http, setupCode])
  const { value: view, failed, reload } = useBackup(http)
  const [file, setFile] = useState(initial ?? '')
  const [password, setPassword] = useState('')
  const [tried, setTried] = useState(false)
  const [failure, setFailure] = useState('')
  const [uploading, setUploading] = useState<{ done: number; total: number } | null>(null)
  const picker = useRef<HTMLInputElement>(null)

  // Asking with the code that was just typed.
  useEffect(() => { if (setupCode) reload() }, [setupCode, reload])

  const check = async (name: string, secret: string) => {
    setFailure('')
    setTried(!!secret)
    try { await inspectBackup(http, { file: name, ...(secret ? { password: secret } : {}) }); reload() } catch (e) { setFailure(why(e)) }
  }
  // A backup chosen from the list on the other tab is checked at once.
  const first = useRef(initial)
  useEffect(() => {
    if (!view || !first.current) return
    const name = first.current
    first.current = undefined
    if (!view.job.running) void check(name, '')
  })

  // The restart can come and go between two looks, so a server that has gone away while it was restoring counts too.
  const restoring = !!view?.job.running && view.job.kind === 'restore'
  const gone = !!view?.job.restarting || (restoring && !!failed)
  useEffect(() => { if (gone) started() }, [gone, started])

  if (!view) {
    if (failed instanceof Failed && failed.code === 'setup_code') return <SetupCode wrong={!!setupCode} use={setSetupCode} />
    return failed ? <LoadFailed what={t('Restore')} why={why(failed)} retry={reload} /> : <Spinner />
  }

  const pick = async (f: File) => {
    setFailure(''); setPassword(''); setUploading({ done: 0, total: f.size })
    try {
      const name = await upload(f, setupCode, (done) => setUploading({ done, total: f.size }))
      setFile(name)
      await check(name, '')
    } catch (e) { setFailure(uploadWhy(e)) } finally { setUploading(null) }
  }
  const stop = async () => { try { await cancelBackup(http); reload() } catch (e) { toast(why(e), { tone: 'danger' }) } }
  const cancelWaiting = async () => { try { await cancelRestore(http); toast(t('The restore was cancelled')); reload() } catch (e) { toast(why(e), { tone: 'danger' }) } }

  const { job, inspection } = view
  const mine = job.kind !== 'create'
  const busy = !!uploading || job.running
  return (
    <div className="app-pad">
      {view.pending && !restoring && (
        <div className="warn-box" role="status">
          <b>{t('A restore is waiting')}</b>
          <p>{t('It happens the next time this server starts.')} {!view.canRestart && t('This server can’t restart itself: stop it and start it again.')}</p>
          <Button size="sm" onClick={() => void cancelWaiting()}>{t('Cancel it')}</Button>
        </div>
      )}
      <div className="bk-choose">
        <input ref={picker} className="sr-only" type="file" accept=".zip,application/zip" tabIndex={-1} aria-label={t('Choose a backup file')} disabled={busy} onChange={(e) => { const f = e.target.files?.[0]; e.target.value = ''; if (f) void pick(f) }} />
        <Button variant={view.files.length ? 'default' : 'primary'} onClick={() => picker.current?.click()} disabled={busy}>{t('Choose a backup file')}</Button>
        {view.files.length > 0 && (
          <Select aria-label={t('Or one already on this server')} value={view.files.some((b) => b.name === file) ? file : ''} disabled={busy} onChange={(e) => { const name = e.target.value; setFile(name); setPassword(''); if (name) void check(name, '') }}
            options={[{ value: '', label: t('Or one already on this server…') }, ...view.files.map((b) => ({ value: b.name, label: `${when(b.createdAt)}, ${fileSize(b.size)}${b.protected ? ', ' + t('protected') : ''}` }))]} />
        )}
      </div>
      {uploading && (
        <div className="bk-progress">
          <p className="bk-phase" role="status">{t('Uploading {done} of {total}', { done: fileSize(uploading.done), total: fileSize(uploading.total) })}</p>
          <Bar value={(uploading.done / Math.max(1, uploading.total)) * 100} label={t('Uploading')} />
        </div>
      )}
      {job.running && mine && <JobProgress job={job} stop={() => void stop()} />}
      {job.running && !mine && <p className="bk-quiet" role="status">{t('Something else is running. This can start when it’s finished.')}</p>}
      {!job.running && mine && job.needsPassword && (
        <form className="bk-pw" noValidate onSubmit={(e) => { e.preventDefault(); if (password) void check(job.file || file, password) }}>
          <Field label={t('This backup is protected. Enter its password')} error={tried ? t('That password doesn’t open this backup. Try again') : undefined}>
            <Input type="password" autoComplete="off" autoFocus value={password} maxLength={LIMITS.BackupInspect.password.maxLength} onChange={(e) => setPassword(e.target.value)} />
          </Field>
          <div><Button type="submit" variant="primary" disabled={!password}>{t('Open it')}</Button></div>
        </form>
      )}
      {!job.running && mine && !job.needsPassword && job.error && (
        <div className="error" role="alert"><b>{job.refused ? t('This backup was refused, and nothing was changed') : t('That didn’t work, and nothing was changed')}</b><br />{job.error}</div>
      )}
      {failure && <div className="error" role="alert">{failure}</div>}
      {inspection && !busy && !job.needsPassword && <Preview key={inspection.name + inspection.createdAt} view={view} inspection={inspection} http={http} firstRun={firstRun} changed={reload} />}
    </div>
  )
}

// Restoring from another computer before there's an account: the same proof as making the first account there.
function SetupCode({ wrong, use }: { wrong: boolean; use: (code: string) => void }) {
  const [code, setCode] = useState('')
  return (
    <form className="bk-pw" noValidate onSubmit={(e) => { e.preventDefault(); if (code.trim()) use(code.trim()) }}>
      <Field label={t('Setup code')} required error={wrong ? t('That setup code isn’t right. Check it and type it again.') : undefined}>
        <Input className="mono" value={code} maxLength={LIMITS.FirstAccount.setupCode.maxLength} autoComplete="off" autoCapitalize="characters" spellCheck={false} onChange={(e) => setCode(e.target.value)} />
      </Field>
      <p className="bk-quiet">{t('You’re on a different device from the server, so it asks for a code to prove the server is yours.')} {t('The server prints the code in its own window when it starts. If it runs without a window, look at what it wrote when it started: the log, or in Docker, its output.')}</p>
      <div><Button type="submit" variant="primary">{t('Continue')}</Button></div>
    </form>
  )
}

// What the check found, and the way to bring it back. Everything in it starts ticked.
function Preview({ view, inspection, http, firstRun, changed }: { view: BackupView; inspection: BackupInspection; http: Http; firstRun?: boolean; changed: () => void }) {
  const [chosen, setChosen] = useState<ReadonlySet<string>>(() => new Set(inspection.parts.map((p) => p.id)))
  const [typed, setTyped] = useState('')
  const { form, problems, failure, busy, check, send } = useFormState<'confirm'>()
  const heading = useRef<HTMLHeadingElement>(null)
  useEffect(() => { heading.current?.focus() }, [])
  const missing = inspection.parts.some((p) => chosen.has(p.id) && p.needs.some((n) => !chosen.has(n)))
  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (busy || missing || !chosen.size || !check(typed === WORD ? {} : { confirm: t('Type {word} in capitals to confirm.', { word: WORD }) })) return
    await send(['confirm'], async () => { await startRestore(http, { confirm: typed, parts: [...chosen] }); changed() })
  }
  const made = { date: when(inspection.createdAt), version: inspection.serverVersion }
  return (
    <div className="bk-preview">
      <h2 className="bk-h" ref={heading} tabIndex={-1}>{t('What’s in it')}</h2>
      <p>{inspection.protected ? t('A backup from {date}, made by version {version}, protected with a password.', made) : t('A backup from {date}, made by version {version}, with no password.', made)} {t('Every file in it checked out.')} {t('It needs {size} of free space to unpack.', { size: fileSize(inspection.needed) })}</p>
      <PartChecks parts={inspection.parts} chosen={chosen} choose={setChosen} legend={t('What to bring back')} size={holds} />
      {missing && <div className="warn-box" role="status">{t('Some of what you’ve chosen needs parts you’ve left out.')}</div>}
      <p className="bk-quiet">{t('Anything you untick stays as it is on this server now, unless it depends on something you’re replacing: watch history, say, can’t stay if the library is replaced, as its numbers would point at other titles.')}</p>
      {inspection.accounts.length > 0 && chosen.has('users') && (
        <div className="bk-block">
          <h3>{t('Who can sign in afterwards')}</h3>
          <ul className="bk-list">{inspection.accounts.map((a) => <li key={a.name}><b>{a.name}</b>{a.admin && ' ' + t('(administrator)')}</li>)}</ul>
          <p className="bk-quiet">{t('These replace the accounts here, with the passwords they had. If you don’t recognise an administrator here, stop: whoever made this backup could sign in.')}</p>
        </div>
      )}
      {inspection.libraries.length > 0 && chosen.has('library') && (
        <div className="bk-block">
          <h3>{t('Folders the server will use')}</h3>
          <ul className="bk-list">{inspection.libraries.map((l) => <li key={l.name}><b>{l.name}</b> ({tn('{count} title', '{count} titles', l.titles)}): <span className="mono">{l.folders.join(', ') || t('no folders')}</span></li>)}</ul>
        </div>
      )}
      <ListBlock title={t('Addresses it would contact')} items={inspection.addresses} />
      <ListBlock title={t('Left out, on purpose')} items={inspection.dropped} warn />
      <ListBlock title={t('Metadata files changed by hand')} items={inspection.handEdited} />
      <ListBlock title={t('Problems in those files')} items={inspection.problems} warn />
      <ListBlock title={t('What happens to sign-ins, keys and modules')} items={inspection.notes} />
      <form ref={form} className="bk-block" noValidate onSubmit={submit}>
        <h3>{t('Bring it back')}</h3>
        <p>{t('What’s on this server now is moved to a safety copy first, and goes back by itself if anything fails. Anything playing is interrupted.')} {view.canRestart ? t('The server restarts.') : t('This server can’t restart itself: stop it and start it again, and it happens then.')} {!firstRun && t('It asks for your password.')}</p>
        <div className="bk-fields">
          <Field label={t('Type {word} to confirm', { word: WORD })} required error={problems.confirm}>
            <Input autoComplete="off" spellCheck={false} value={typed} maxLength={20} onChange={(e) => setTyped(e.target.value)} />
          </Field>
        </div>
        {failure && <div className="error" role="alert">{failure}</div>}
        <div className="bk-actions"><Button type="submit" variant="danger" busy={busy} disabled={missing || !chosen.size}>{t('Restore this backup')}</Button></div>
      </form>
    </div>
  )
}

/** How the last restore went, and the way to undo it. */
export function LastRestore({ view, started }: { view: BackupView; started: (words: string) => void }) {
  const { http } = useSession()
  const [busy, setBusy] = useState(false)
  const { last, safety: [copy] } = view
  if (!last && !copy) return null
  const undo = async () => {
    if (!await ask({ title: t('Undo the last restore?'), body: t('What the restore replaced goes back, and what’s here now is replaced. The server restarts.'), confirm: t('Put it back'), cancel: t('Keep things as they are'), danger: true })) return
    setBusy(true)
    try { await undoRestore(http, { copy: copy.name }); started(t('The server is restarting to put things back.')) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  return (
    <Section title={t('The last restore')}>
      <div className="app-pad">
        {last && !last.ok && <div className="error" role="alert"><b>{t('The last restore didn’t work')}</b><br />{last.error}</div>}
        {last?.ok && (
          <>
            <p className="bk-phase">{last.mode === 'undo' ? t('Put back as it was') : last.mode === 'recovery' ? t('Put back after an interrupted restore') : t('Restored')}</p>
            <p className="bk-quiet">{last.name ? t('{date} from {name}', { date: when(last.at), name: last.name }) : when(last.at)}</p>
            {last.notes.map((n) => <p key={n} className="bk-quiet">{n}</p>)}
          </>
        )}
        {copy && (
          <>
            <p className="bk-quiet">{t('A safety copy from {date} holds what the last restore replaced.', { date: when(copy.at) })}</p>
            <div className="bk-actions"><Button busy={busy} onClick={() => void undo()}>{t('Undo the last restore')}</Button></div>
          </>
        )}
      </div>
    </Section>
  )
}
