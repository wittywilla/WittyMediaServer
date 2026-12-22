// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react'
import { Link, useSearchParams } from 'react-router-dom'
import { t, tk } from '../../i18n'
import { IconDownload, IconTrash } from '../../icons'
import { Button } from '../../ui/Button'
import { Segmented, Tabs } from '../../ui/Choice'
import { Field, Input, Select, Switch } from '../../ui/Field'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { cancelBackup, createBackup, deleteBackup, estimateBackup, LIMITS, linkBackup, setBackupFolder, setBackupSchedule, type BackupFile, type BackupFrequency, type BackupView } from '../api/client.generated'
import { useFormState } from '../forms'
import { useSession } from '../session'
import { LoadFailed, PageHead, Row, Section, Spinner } from '../ui/parts'
import { fileSize, why } from '../words'
import { JobProgress, LastRestore, PartChecks, RESTORE_PATIENCE_MS, RestoreFlow, restoreLate, useBackup, when } from './Restore'
import { Restarting } from './Restarting'

// Backup: a ZIP of the server's data and metadata, and bringing one back. The server does the work, so this page can be
// left and come back to. Whatever needs the password again asks for it by itself, as everywhere (see Confirm).

type Tab = 'make' | 'restore' | 'schedule'
type Passwords = 'password' | 'again'
const MIN = LIMITS.BackupCreate.password.minLength
const MAX = LIMITS.BackupCreate.password.maxLength
const WEEKDAYS = [tk('Sunday'), tk('Monday'), tk('Tuesday'), tk('Wednesday'), tk('Thursday'), tk('Friday'), tk('Saturday')]

export function Backup() {
  const { http } = useSession()
  const { value: view, failed, reload } = useBackup(http)
  // The tab is in the address, so a link can open it and it stays when the page is loaded again.
  const [params, setParams] = useSearchParams()
  const asked = params.get('tab')
  const tab: Tab = asked === 'restore' || asked === 'schedule' ? asked : 'make'
  const setTab = useCallback((to: Tab) => setParams((p) => { const n = new URLSearchParams(p); if (to === 'make') n.delete('tab'); else n.set('tab', to); return n }, { replace: true }), [setParams])
  const [initial, setInitial] = useState('')
  const [waiting, setWaiting] = useState('')
  const restarts = useCallback(() => setWaiting(t('The server is restarting to bring your data in. This can take a minute.') + ' ' + t('Everyone signs in again afterwards.')), [])
  const other = !!view?.job.running && view.job.kind !== 'create'
  useEffect(() => { if (other) setTab('restore') }, [other, setTab])
  const title = t('Backup')

  if (waiting) return <Restarting title={title} words={waiting} late={restoreLate()} patience={RESTORE_PATIENCE_MS} />
  if (!view) return <><PageHead title={title} />{failed ? <LoadFailed what={title} why={why(failed)} retry={reload} /> : <Spinner />}</>
  return (
    <>
      <PageHead title={title} desc={t('A ZIP of your data and metadata, for when something goes wrong or you move to another machine. Bring one back here, or from first-time setup after a reset.')} />
      <Tabs<Tab> value={tab} onChange={(to) => { setInitial(''); setTab(to) }} label={title} panelId="bk-panel" items={[{ value: 'make', label: t('Back up') }, { value: 'restore', label: t('Restore') }, { value: 'schedule', label: t('Schedule') }]} />
      <div id="bk-panel" role="tabpanel" aria-label={tab === 'make' ? t('Back up') : tab === 'restore' ? t('Restore') : t('Schedule')}>
        {tab === 'make' && <><Make view={view} changed={reload} /><Files view={view} changed={reload} restore={(name) => { setInitial(name); setTab('restore') }} /></>}
        {tab === 'restore' && (
          <>
            <Section title={t('Restore a backup')} desc={<>{t('Bring back a backup from this server or from a file. Every file is checked before anything changes, and archives that don’t pass are refused.')} {t('To start again first, see')} <Link to="/settings/reset">{t('Reset')}</Link>.</>}>
              <RestoreFlow initial={initial} started={restarts} />
            </Section>
            <LastRestore view={view} started={setWaiting} />
          </>
        )}
        {tab === 'schedule' && <><Folder key={view.chosenFolder ?? ''} view={view} changed={reload} /><Schedule view={view} changed={reload} /></>}
      </div>
    </>
  )
}

// What is wrong with a new password typed twice, if anything.
const passwordProblems = (password: string, again: string): Partial<Record<Passwords, string>> => (
  password.length < MIN ? { password: t('That’s too short: it needs at least {min} characters.', { min: MIN }) } : password !== again ? { again: t('These aren’t the same.') } : {}
)

function NewPassword({ password, again, setPassword, setAgain, problems }: { password: string; again: string; setPassword: (v: string) => void; setAgain: (v: string) => void; problems: Partial<Record<Passwords, string>> }) {
  return (
    <div className="bk-fields">
      <Field label={t('Password')} hint={t('At least {min} characters. If you lose it, nobody can open the backup.', { min: MIN })} error={problems.password}>
        <Input type="password" autoComplete="new-password" value={password} maxLength={MAX} onChange={(e) => setPassword(e.target.value)} />
      </Field>
      <Field label={t('The same again')} error={problems.again}>
        <Input type="password" autoComplete="new-password" value={again} maxLength={MAX} onChange={(e) => setAgain(e.target.value)} />
      </Field>
    </div>
  )
}

// ---------------------------------------------------------------- making one

function Make({ view, changed }: { view: BackupView; changed: () => void }) {
  const { http } = useSession()
  const [chosen, setChosen] = useState<ReadonlySet<string>>(() => new Set(view.parts.filter((p) => p.default).map((p) => p.id)))
  const [sizes, setSizes] = useState<Record<string, number> | null>(null)
  const [protect, setProtect] = useState(true)
  const [password, setPassword] = useState('')
  const [again, setAgain] = useState('')
  const { form, problems, failure, busy, check, send } = useFormState<Passwords>()
  useEffect(() => {
    let live = true
    // Only a nicety: without it the page says nothing about sizes.
    estimateBackup(http).then((r) => { if (live) setSizes(Object.fromEntries(r.parts.map((p) => [p.id, p.bytes]))) }, () => {})
    return () => { live = false }
  }, [http])
  const { job } = view
  const making = job.running && job.kind === 'create'
  // When it's done, the answer takes the focus the Stop button had.
  const answer = useRef<HTMLDivElement>(null)
  const was = useRef(false)
  useEffect(() => { if (was.current && !making) answer.current?.focus(); was.current = making }, [making])

  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (busy || job.running || !chosen.size || !check(protect ? passwordProblems(password, again) : {})) return
    await send(['password'], async () => {
      await createBackup(http, { parts: [...chosen], ...(protect ? { password } : {}) })
      setPassword(''); setAgain(''); changed()
    })
  }
  const stop = async () => { try { await cancelBackup(http); changed() } catch (e) { toast(why(e), { tone: 'danger' }) } }
  const total = sizes && [...chosen].reduce((n, id) => n + (sizes[id] ?? 0), 0)
  return (
    <form ref={form} noValidate onSubmit={submit}>
      <Section title={t('What to include')} desc={t('Your media files are never in a backup, however large or small it is. Neither are modules, game cores, BIOS files, logs or sign-ins.')}>
        <div className="app-pad">
          <PartChecks parts={view.parts} chosen={chosen} choose={setChosen} legend={t('What to include')}
            size={(p) => { const n = sizes?.[p.id]; return n === undefined ? undefined : n > 0 ? t('about {size}', { size: fileSize(n) }) : t('empty') }} />
          {total !== null && <p className="bk-quiet">{t('About {size} before compression.', { size: fileSize(total) })}</p>}
        </div>
      </Section>
      <Section title={t('Protect it with a password')} desc={t('Real encryption: AES-256, with the key made from your password. It also proves nobody has changed the backup.')}>
        <Row label={t('Protect with a password')} desc={protect ? t('Everything comes back: API keys, two-factor sign-in, share links and this server’s identity.') : t('API keys, two-factor secrets, share links and logins in addresses are left out, so you add them again after a restore. Account passwords are in it as hashes, and titles and folder names can be read by anyone who has the file.')}>
          <Switch label={t('Protect with a password')} checked={protect} onChange={setProtect} />
        </Row>
        {protect && <div className="app-pad"><NewPassword {...{ password, again, setPassword, setAgain, problems }} /></div>}
      </Section>
      <Section title={t('Make the backup')}>
        <div className="app-pad">
          {making ? <JobProgress job={job} stop={() => void stop()} /> : (
            <div ref={answer} tabIndex={-1} className="bk-answer">
              {job.kind === 'create' && job.result && (
                <div className={job.problems.length ? 'warn-box' : 'set-prose'} role="status">
                  <p><b>{job.result}</b></p>
                  {job.file && <p>{t('It’s below, as')} <code>{job.file}</code>. {t('A copy on another drive is what saves you if this one fails, so download it.')}</p>}
                  {job.problems.length > 0 && <ul className="bk-list">{job.problems.slice(0, 20).map((p) => <li key={p}>{p}</li>)}</ul>}
                </div>
              )}
              {job.kind === 'create' && job.error && <div className="error" role="alert"><b>{t('No backup was made')}</b><br />{job.error}</div>}
              {failure && <div className="error" role="alert">{failure}</div>}
              {job.running && <p className="bk-quiet" role="status">{t('Something else is running. This can start when it’s finished.')}</p>}
              {!chosen.size && <p className="bk-quiet" role="status">{t('Choose at least one thing to include.')}</p>}
              <div className="bk-actions"><Button type="submit" variant="primary" busy={busy} disabled={job.running || !chosen.size}>{t('Make a backup now')}</Button></div>
            </div>
          )}
        </div>
      </Section>
    </form>
  )
}

function Files({ view, changed, restore }: { view: BackupView; changed: () => void; restore: (name: string) => void }) {
  const { http } = useSession()
  const [busy, setBusy] = useState('')
  const act = async (what: string, run: () => Promise<void>) => {
    setBusy(what)
    try { await run() } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy('') }
  }
  const download = (b: BackupFile) => act('get' + b.name, async () => {
    const { url } = await linkBackup(http, b.name)
    const a = document.createElement('a')
    a.href = url
    a.download = b.name
    document.body.append(a)
    a.click()
    a.remove()
  })
  const remove = async (b: BackupFile) => {
    if (!await ask({ title: t('Delete this backup for good?'), body: t('{name} ({size}). A backup is the way back after something goes wrong, so this asks for your password.', { name: b.name, size: fileSize(b.size) }), confirm: t('Delete it'), danger: true })) return
    await act('gone' + b.name, async () => { await deleteBackup(http, b.name); toast(t('Backup deleted')); changed() })
  }
  return (
    <Section title={t('Backups on this server')} desc={view.chosenFolder
      ? <>{t('New ones go to')} <code>{view.folder}</code>{t(', the folder you chose under Schedule. Ones made before that, in the data folder, are listed too.')}</>
      : <>{t('In')} <code>{view.folder}</code>. {t('They stay through a reset that keeps a copy, and stay on the same drive as everything else, so download one, or choose a folder on another drive under Schedule.')}</>}>
      {view.files.length === 0 ? <div className="app-pad"><p className="bk-quiet">{t('None yet.')}</p></div> : (
        <ul className="bk-files">
          {view.files.map((b) => (
            <li key={b.name} className="bk-file">
              <div className="bk-file-text">
                <b>{when(b.createdAt)}</b>
                <span className="bk-quiet">{[
                  fileSize(b.size), b.protected ? t('Password protected') : t('Secrets left out'), b.auto && t('Scheduled'),
                  view.chosenFolder && (b.elsewhere ? t('In your folder') : t('In the data folder')), b.version && t('Version {version}', { version: b.version }),
                ].filter(Boolean).join(' · ')}</span>
                <small className="mono bk-name">{b.name}</small>
              </div>
              <div className="bk-file-actions">
                <Button icon={<IconDownload />} busy={busy === 'get' + b.name} disabled={!!busy} onClick={() => void download(b)} aria-label={t('Download {name}', { name: b.name })}>{t('Download')}</Button>
                <Button disabled={!!busy || view.job.running} onClick={() => restore(b.name)} aria-label={t('Restore {name}', { name: b.name })}>{t('Restore')}</Button>
                <Button variant="ghost" icon={<IconTrash />} busy={busy === 'gone' + b.name} disabled={!!busy} onClick={() => void remove(b)} aria-label={t('Delete {name}', { name: b.name })}>{t('Delete')}</Button>
              </div>
            </li>
          ))}
        </ul>
      )}
    </Section>
  )
}

// ---------------------------------------------------------------- the folder

// Typed as a path: a second drive or a share. The server checks it and leaves a marker in it, so a drive that isn't
// plugged in is noticed and not written to; a folder that lost its marker is chosen again.
function Folder({ view, changed }: { view: BackupView; changed: () => void }) {
  const { http } = useSession()
  const [folder, setFolder] = useState(view.chosenFolder ?? '')
  const { form, problems, failure, busy, check, send } = useFormState<'folder'>()
  const differs = folder.trim() !== (view.chosenFolder ?? '') || !!view.folderProblem
  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (busy || !differs || !check({})) return
    const to = folder.trim()
    await send(['folder'], async () => { await setBackupFolder(http, { folder: to }); toast(to ? t('Backups will go to {folder}', { folder: to }) : t('Backups will go to the data folder')); changed() })
  }
  return (
    <Section title={t('Where backups go')} desc={t('Keep them on a second drive or a network folder, so they survive if this drive fails. Make the folder first, then type its whole path. Backups made by hand go there too.')}>
      <form ref={form} className="bk-folder app-pad" noValidate onSubmit={submit}>
        {view.folderProblem && <div className="warn-box" role="alert"><b>{t('Backups can’t be made there now')}</b><br />{view.folderProblem}</div>}
        <Field label={t('Folder')} hint={t('Empty: the data folder, {folder}', { folder: view.defaultFolder ?? '' })} error={problems.folder}>
          <Input className="mono" value={folder} spellCheck={false} autoComplete="off" placeholder={view.defaultFolder} maxLength={LIMITS.BackupFolder.folder.maxLength} onChange={(e) => setFolder(e.target.value)} />
        </Field>
        {failure && <div className="error" role="alert"><b>{t('The folder wasn’t changed')}</b><br />{failure}</div>}
        {differs && <><p className="bk-quiet">{t('Backups hold everyone’s account, so choosing where they go asks for your password.')}</p><div><Button type="submit" variant="primary" busy={busy}>{t('Use this folder')}</Button></div></>}
      </form>
    </Section>
  )
}

// ---------------------------------------------------------------- the schedule

function Schedule({ view, changed }: { view: BackupView; changed: () => void }) {
  const { http } = useSession()
  const kept = view.schedule
  const [s, setS] = useState({ frequency: kept.frequency, hour: kept.hour, weekday: kept.weekday, keep: String(kept.keep) })
  const [chosen, setChosen] = useState<ReadonlySet<string>>(() => new Set(kept.parts))
  const [replacing, setReplacing] = useState(false)
  const [password, setPassword] = useState('')
  const [again, setAgain] = useState('')
  const { form, problems, failure, busy, check, send } = useFormState<Passwords | 'keep'>()
  const on = s.frequency !== 'off'
  const asksPassword = on && (replacing || !kept.protected)
  const keep = Number(s.keep)

  const save = async (clearPassword: boolean) => {
    const secret = asksPassword && !clearPassword ? password : ''
    const whole = Number.isInteger(keep) && keep >= 1 && keep <= 365
    // Replacing a password needs a new one; a schedule that never had one may go without.
    if (busy || (on && !chosen.size) || !check({ ...(whole ? {} : { keep: t('A number from 1 to 365.') }), ...(secret || again || (replacing && !clearPassword) ? passwordProblems(password, again) : {}) })) return
    await send(['password', 'keep'], async () => {
      // With nothing chosen, which only a schedule that is off may have, the usual parts are kept.
      await setBackupSchedule(http, { frequency: s.frequency, hour: s.hour, weekday: s.weekday, keep, ...(chosen.size ? { parts: [...chosen] } : {}), ...(secret ? { password: secret } : {}), ...(clearPassword ? { clearPassword } : {}) })
      setPassword(''); setAgain(''); setReplacing(false)
      toast(clearPassword ? t('Scheduled backups no longer have a password') : t('Schedule saved')); changed()
    })
  }
  const clear = async () => {
    if (await ask({ title: t('Take the password off?'), body: t('Backups made from now on aren’t encrypted, and secrets are left out of them. Ones already made keep theirs.'), confirm: t('Remove it'), danger: true })) await save(true)
  }
  return (
    <Section title={t('Back up by itself')} desc={t('The backup is made in the background at the time you choose. If the server was off, it’s made soon after it next starts.')}>
      <form ref={form} noValidate onSubmit={(e) => { e.preventDefault(); void save(false) }}>
        <Row label={t('How often')}>
          <Segmented<BackupFrequency> label={t('How often')} value={s.frequency} onChange={(frequency) => setS({ ...s, frequency })} options={[{ value: 'off', label: t('Off') }, { value: 'daily', label: t('Every day') }, { value: 'weekly', label: t('Every week') }]} />
        </Row>
        {on && (
          <>
            {s.frequency === 'weekly' && <Row label={t('On')}><Select value={String(s.weekday)} onChange={(e) => setS({ ...s, weekday: Number(e.target.value) })} options={WEEKDAYS.map((d, i) => ({ value: String(i), label: t(d) }))} /></Row>}
            <Row label={t('At')} desc={t('In the server’s own time zone.')}><Select value={String(s.hour)} onChange={(e) => setS({ ...s, hour: Number(e.target.value) })} options={Array.from({ length: 24 }, (_, h) => ({ value: String(h), label: `${String(h).padStart(2, '0')}:00` }))} /></Row>
            <div className="app-pad">
              <Field label={t('Keep the newest')} error={problems.keep} hint={keep < kept.keep ? t('Keeping fewer deletes backups at the next run, so this asks for your password.') : t('Older scheduled backups are deleted. Ones you make yourself never are.')}>
                <Input type="number" inputMode="numeric" min={1} max={365} value={s.keep} onChange={(e) => setS({ ...s, keep: e.target.value })} />
              </Field>
            </div>
            <div className="app-pad">
              <h3>{t('What to include')}</h3>
              <PartChecks parts={view.parts} chosen={chosen} choose={setChosen} legend={t('What each scheduled backup includes.')} />
              {!chosen.size && <p className="bk-quiet" role="status">{t('Choose at least one thing to include.')}</p>}
            </div>
            <div className="app-pad">
              <h3>{t('Password')}</h3>
              <p className="bk-quiet">{t('This server keeps a key made from the password, not the password itself. It opens these backups, as anyone who has this server’s database could anyway.')}</p>
              {asksPassword ? (
                <>
                  <NewPassword {...{ password, again, setPassword, setAgain, problems }} />
                  {!kept.protected && !password && <p className="bk-quiet">{t('With no password, secrets are left out of these backups.')}</p>}
                  {replacing && <div className="bk-actions"><Button variant="ghost" onClick={() => { setReplacing(false); setPassword(''); setAgain('') }}>{t('Keep the one it has')}</Button></div>}
                </>
              ) : (
                <><p>{t('Scheduled backups are protected.')}</p><div className="bk-actions"><Button onClick={() => setReplacing(true)}>{t('Change the password')}</Button><Button variant="ghost" busy={busy} onClick={() => void clear()}>{t('Remove it')}</Button></div></>
              )}
            </div>
          </>
        )}
        <div className="app-pad">
          {view.lastAuto && <p className="bk-quiet">{t('Last made {when}.', { when: when(view.lastAuto) })}</p>}
          {view.lastError && <div className="error" role="alert"><b>{t('The last scheduled backup failed')}</b><br />{view.lastError}</div>}
          {failure && <div className="error" role="alert">{failure}</div>}
          <div className="bk-actions"><Button type="submit" variant="primary" busy={busy} disabled={on && !chosen.size}>{t('Save')}</Button></div>
        </div>
      </form>
    </Section>
  )
}
