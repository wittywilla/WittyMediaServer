// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useRef, useState, type FormEvent } from 'react'
import { date, t, tn, tx, calendar, weekdayName, weekOrder } from '../../i18n'
import { fileSizeText } from '../../sizeText'
import { Button } from '../../ui/Button'
import { Field, Input, Select } from '../../ui/Field'
import { Notice } from '../../ui/Notice'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { cancelBackup, createBackup, deleteBackup, estimateBackup, getBackup, inspectBackup, LIMITS, linkBackup, setBackupFolder, setBackupSchedule, type BackupFile, type BackupFrequency, type BackupJob, type BackupPart, type BackupView } from '../api/client.generated'
import { useChanges } from '../events'
import { FolderPicker } from '../FolderPicker'
import { useFormState, useReload } from '../forms'
import { useWhile } from '../restart'
import { saveFile } from '../screens/files'
import { useSession } from '../session'
import { Bar, LoadFailed, PageHead, Row, Section, Spinner, Tick } from '../ui/parts'
import { why } from '../words'
import { flip, passwordProblem, percent, sameSchedule } from './backupModel'
import { LastRestore, Restore } from './Restore'
import { linked } from '../../ui/linked'

// Backups: making one, the ones kept, where they go, the schedule, and bringing one back (Restore.tsx).

export const whenText = (at: string) => date(at, { dateStyle: 'medium', timeStyle: 'short' })
const LEAST = LIMITS.BackupCreate.password.minLength

export function Backup() {
  const { http } = useSession()
  const { value: view, failed, reload, set } = useReload(() => getBackup(http))
  useChanges(['tasks'], reload)
  // Whether a backup was checked from this page: what was found then takes the focus.
  const asked = useRef(false)
  // A scheduled backup is no task, so while one runs it is asked after now and then.
  useWhile(!!view?.job.running, 5000, reload)
  if (!view) return failed ? <LoadFailed what={t('Backup')} why={why(failed)} retry={reload} /> : <Spinner />
  const check = async (file: string, password?: string) => {
    asked.current = true
    try { await inspectBackup(http, { file, password }); reload() } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <>
      <PageHead title={t('Backup')} desc={t('A ZIP of your data and metadata, for when something goes wrong or you move to another machine. Your media files are never in it.')} />
      <Make view={view} changed={reload} />
      <Kept view={view} changed={reload} restore={(name) => { document.getElementById('restore')?.scrollIntoView({ block: 'start' }); void check(name) }} />
      <Folder key={view.chosenFolder ?? ''} view={view} saved={set} />
      <Schedule key={JSON.stringify(view.schedule)} view={view} changed={reload} />
      <Restore view={view} changed={reload} check={check} asked={asked.current} />
      <LastRestore view={view} />
    </>
  )
}

/** How far the job going is, with a way to stop it. */
export function JobProgress({ job, changed }: { job: BackupJob; changed: () => void }) {
  const { http } = useSession()
  const [stopping, setStopping] = useState(false)
  const stop = async () => {
    setStopping(true)
    try { await cancelBackup(http); changed() } catch (e) { toast(why(e), { tone: 'danger' }); setStopping(false) }
  }
  const phase = job.phase ? tx(job.phase) : t('Working…')
  return (
    <div className="app-pad">
      <p role="status">{phase}</p>
      <Bar value={percent(job.done, job.total)} label={phase} />
      {job.total > 0 && <p className="muted">{t('{done} of about {total}. You can leave this page while it runs.', { done: fileSizeText(job.done), total: fileSizeText(job.total) })}</p>}
      <div className="app-actions"><Button busy={stopping} onClick={() => void stop()}>{t('Stop')}</Button></div>
    </div>
  )
}

/** The parts to choose from. One that needs another brings it along. */
export function Parts({ parts, chosen, choose, label, more }: { parts: Pick<BackupPart, 'id' | 'label' | 'description' | 'needs'>[]; chosen: Set<string>; choose: (to: Set<string>) => void; label: string; more?: (id: string) => string }) {
  return (
    <div className="app-ticks" role="group" aria-label={label}>
      {parts.map((p) => <Tick key={p.id} checked={chosen.has(p.id)} title={tx(p.label)} text={[tx(p.description), more?.(p.id)].filter(Boolean).join(' ')}
        onChange={(on) => choose(flip(parts, chosen, p.id, on))} />)}
    </div>
  )
}

const passwordWords = (problem: ReturnType<typeof passwordProblem>) => ({
  password: problem === 'short' ? tn('Use at least {count} character.', 'Use at least {count} characters.', LEAST) : undefined,
  again: problem === 'different' ? t('The two passwords are different. Type it again.') : undefined,
})
/** Only what is wrong, as useFormState takes it. */
const wrongOnly = <T extends object>(found: T): Partial<T> => Object.fromEntries(Object.entries(found).filter(([, v]) => v)) as Partial<T>

// ---------------------------------------------------------------- making one

function Make({ view, changed }: { view: BackupView; changed: () => void }) {
  const { http } = useSession()
  const sizes = useReload(() => estimateBackup(http))
  const [chosen, setChosen] = useState(() => new Set(view.parts.filter((p) => p.default).map((p) => p.id)))
  const [password, setPassword] = useState('')
  const [again, setAgain] = useState('')
  const f = useFormState<'password' | 'again' | 'parts'>()
  const job = view.job
  const making = job.running && job.kind === 'create'
  const size = (id: string) => sizes.value?.parts.find((p) => p.id === id)?.bytes ?? 0
  const all = view.parts.reduce((sum, p) => sum + (chosen.has(p.id) ? size(p.id) : 0), 0)
  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (f.busy || !f.check(wrongOnly(passwordWords(passwordProblem(password, again, LEAST))))) return
    void f.send(['password'], async () => {
      await createBackup(http, { parts: [...chosen], password: password || undefined })
      setPassword(''); setAgain('')
      changed()
    })
  }
  return (
    <Section title={t('Back up now')} desc={view.folder && <>{t('It’s kept in this folder on the server’s computer:')} <bdi className="app-path">{view.folder}</bdi></>}>
      {view.folderProblem && <Notice tone="warn" title={t('Backups can’t be made there now')}>{view.folderProblem}</Notice>}
      {making ? <JobProgress job={job} changed={changed} /> : (
        <form ref={f.form} className="ui-dialog-form app-pad" noValidate onSubmit={submit}>
          <Parts parts={view.parts} chosen={chosen} choose={setChosen} label={t('What to back up')} more={(id) => (size(id) ? t('About {size}.', { size: fileSizeText(size(id)) }) : '')} />
          <Field label={t('Password for this backup')} error={f.problems.password} hint={t('Optional. It seals the backup, and keeps keys and other secrets in it, which are left out without one. Nobody can open the backup if it’s lost.')}>
            <Input type="password" autoComplete="new-password" maxLength={LIMITS.BackupCreate.password.maxLength} value={password} onChange={(e) => setPassword(e.target.value)} />
          </Field>
          {password && <Field label={t('The same password again')} error={f.problems.again}>
            <Input type="password" autoComplete="new-password" maxLength={LIMITS.BackupCreate.password.maxLength} value={again} onChange={(e) => setAgain(e.target.value)} />
          </Field>}
          {f.failure && <div className="error" role="alert">{f.failure}</div>}
          <div className="app-actions">
            <Button type="submit" variant="primary" busy={f.busy} disabled={!chosen.size || job.running || !!view.folderProblem}>{t('Back up now')}</Button>
          </div>
          {all > 0 && <p className="muted">{t('About {size} before it’s packed.', { size: fileSizeText(all) })}</p>}
          {job.running && <p className="muted" role="status">{t('Something else is running. This can start when it’s finished.')}</p>}
        </form>
      )}
      {!job.running && job.kind === 'create' && (job.error
        ? <Notice tone="danger" title={t('No backup was made')}>{job.error}</Notice>
        : job.result && <Notice tone="ok" title={t('The backup is made')}>{tx(job.result)}{job.problems.length > 0 && <ul>{job.problems.slice(0, 20).map((p) => <li key={p} dir="auto">{p}</li>)}</ul>}</Notice>)}
    </Section>
  )
}

// ---------------------------------------------------------------- the ones kept

function Kept({ view, changed, restore }: { view: BackupView; changed: () => void; restore: (name: string) => void }) {
  const { http } = useSession()
  const [busy, setBusy] = useState('')
  const act = async (file: BackupFile, run: () => Promise<void>) => {
    setBusy(file.name)
    try { await run() } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy('') }
  }
  const download = async (file: BackupFile) => {
    if (!await ask({ title: t('Download this backup?'), body: t('It holds everyone’s account and what they watched. Keep it where only you can reach it.'), confirm: t('Download') })) return
    await act(file, async () => saveFile((await linkBackup(http, file.name)).url, file.name))
  }
  const remove = async (file: BackupFile) => {
    if (!await ask({ title: t('Delete this backup?'), body: t('{name} ({size}) is deleted for good. This can’t be undone.', { name: file.name, size: fileSizeText(file.size) }), confirm: t('Delete'), danger: true })) return
    await act(file, async () => { await deleteBackup(http, file.name); changed(); toast(t('Backup deleted')) })
  }
  return (
    <Section title={t('Backups on this server')} desc={t('One on the same drive as everything else is lost with it: download one, or keep them on another drive.')}>
      {view.files.length === 0 ? <p className="muted app-pad">{t('None yet.')}</p> : view.files.map((file) => (
        <Row key={file.name} label={<>{whenText(file.createdAt)}{file.auto && <span className="set-pill">{t('Scheduled')}</span>}{file.protected && <span className="set-pill">{t('Password protected')}</span>}</>}
          desc={<>
            <bdi>{[fileSizeText(file.size), file.version && t('Version {version}', { version: file.version }), view.chosenFolder && (file.elsewhere ? t('In your folder') : t('In the data folder'))].filter(Boolean).join(' · ')}</bdi>
            <span className="app-paths"><bdi>{file.name}</bdi></span>
          </>}>
          <Button size="sm" disabled={busy === file.name} onClick={() => void download(file)} aria-label={t('Download {name}', { name: file.name })}>{t('Download')}</Button>
          <Button size="sm" disabled={view.job.running} onClick={() => restore(file.name)} aria-label={t('Restore {name}', { name: file.name })}>{t('Restore')}</Button>
          <Button size="sm" busy={busy === file.name} onClick={() => void remove(file)} aria-label={t('Delete {name}', { name: file.name })}>{t('Delete')}</Button>
        </Row>
      ))}
    </Section>
  )
}

// ---------------------------------------------------------------- where they go

function Folder({ view, saved }: { view: BackupView; saved: (view: BackupView) => void }) {
  const { http } = useSession()
  const [folder, setFolder] = useState(view.chosenFolder ?? '')
  const [picking, setPicking] = useState(false)
  const f = useFormState<'folder'>()
  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (f.busy || !f.check({})) return
    void f.send(['folder'], async () => {
      const now = await setBackupFolder(http, { folder: folder.trim() })
      toast(now.chosenFolder ? t('Backups will go to {folder}', { folder: now.chosenFolder }) : t('Backups will go to the data folder'))
      setFolder(now.chosenFolder ?? '')
      saved(now)
    })
  }
  // A folder that lost its marker is chosen again to carry on.
  const changed = folder.trim() !== (view.chosenFolder ?? '') || !!view.folderProblem
  return (
    <Section title={t('Where backups go')} desc={t('Keep them on a second drive or a network folder, so they survive if this drive fails. The folder has to be there already.')}>
      <form ref={f.form} className="ui-dialog-form app-pad" noValidate onSubmit={submit}>
        <Field label={t('Folder')} error={f.problems.folder} hint={<>{linked(t('Empty: the data folder’s own, {folder}'), { folder: <bdi className="app-path">{view.defaultFolder}</bdi> })}</>}>
          <Input className="mono" dir="ltr" value={folder} spellCheck={false} autoComplete="off" maxLength={LIMITS.BackupFolder.folder.maxLength} onChange={(e) => setFolder(e.target.value)} />
        </Field>
        {f.failure && <div className="error" role="alert">{f.failure}</div>}
        <div className="app-actions">
          <Button onClick={() => setPicking(true)}>{t('Browse')}</Button>
          <Button type="submit" variant="primary" busy={f.busy} disabled={!changed}>{t('Use this folder')}</Button>
        </div>
      </form>
      {picking && <FolderPicker onClose={() => setPicking(false)} onPick={(path) => { setFolder(path); setPicking(false) }} />}
    </Section>
  )
}

// ---------------------------------------------------------------- the schedule

// 1 January 2023 was a Sunday, which is day 0.
const weekday = (day: number) => weekdayName(day || 7)
const hourText = (hour: number) => calendar(new Date(2023, 0, 1, hour), { hour: 'numeric', minute: '2-digit' })
const count = (n: number) => Array.from({ length: n }, (_, i) => i)

function Schedule({ view, changed }: { view: BackupView; changed: () => void }) {
  const { http } = useSession()
  const kept = view.schedule
  const [draft, setDraft] = useState(kept)
  const [keep, setKeep] = useState(String(kept.keep))
  const [password, setPassword] = useState('')
  const [again, setAgain] = useState('')
  const [changing, setChanging] = useState(!kept.protected)
  const f = useFormState<'keep' | 'password' | 'again'>()
  const limits = LIMITS.BackupScheduleChange.keep
  const now = { ...draft, keep: Number(keep) }
  const send = async (more: { password?: string; clearPassword?: boolean }) => {
    await setBackupSchedule(http, { frequency: now.frequency, hour: now.hour, weekday: now.weekday, keep: now.keep, parts: now.parts, ...more })
    setPassword(''); setAgain('')
    changed()
  }
  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (f.busy) return
    const keepWrong = !/^[0-9]+$/.test(keep) || now.keep < limits.minimum || now.keep > limits.maximum
    if (!f.check(wrongOnly({ keep: keepWrong ? t('A number from {least} to {most}.', { least: limits.minimum, most: limits.maximum }) : undefined, ...(changing ? passwordWords(passwordProblem(password, again, LEAST)) : {}) }))) return
    void f.send(['keep', 'password'], async () => { await send({ password: (changing && password) || undefined }); toast(t('Schedule saved')) })
  }
  const clear = async () => {
    if (!await ask({ title: t('Take the password away?'), body: t('New scheduled backups can be opened by anyone who has the file, and secrets are left out of them. The ones already made keep theirs.'), confirm: t('Take it away'), danger: true })) return
    void f.send([], async () => { await send({ clearPassword: true }); toast(t('Scheduled backups no longer have a password')) })
  }
  const on = draft.frequency !== 'off'
  return (
    <Section title={t('Schedule')} desc={t('Backups the server makes by itself, and how many of those it keeps.')}>
      <form ref={f.form} className="ui-dialog-form app-pad" noValidate onSubmit={submit}>
        <Field label={t('Make a backup')}>
          <Select value={draft.frequency} onChange={(e) => setDraft({ ...draft, frequency: e.target.value as BackupFrequency })}
            options={[{ value: 'off', label: t('Never') }, { value: 'daily', label: t('Every day') }, { value: 'weekly', label: t('Every week') }]} />
        </Field>
        {draft.frequency === 'weekly' && <Field label={t('Day')}>
          <Select value={draft.weekday} onChange={(e) => setDraft({ ...draft, weekday: Number(e.target.value) })} options={weekOrder().map((d) => ({ value: String(d % 7), label: weekday(d % 7) }))} />
        </Field>}
        {on && <>
          <Field label={t('Time')} hint={t('By the clock of the server’s computer.')}>
            <Select value={draft.hour} onChange={(e) => setDraft({ ...draft, hour: Number(e.target.value) })} options={count(24).map((h) => ({ value: String(h), label: hourText(h) }))} />
          </Field>
          <Field label={t('How many to keep')} error={f.problems.keep} hint={now.keep < kept.keep ? t('Fewer than now: the oldest scheduled ones are deleted the next time one is made.') : t('The oldest scheduled ones go first. Backups made by hand are never deleted.')}>
            <Input inputMode="numeric" maxLength={3} autoComplete="off" value={keep} onChange={(e) => setKeep(e.target.value.replace(/\D/g, ''))} />
          </Field>
          <Parts parts={view.parts} chosen={new Set(draft.parts)} choose={(to) => setDraft({ ...draft, parts: [...to] })} label={t('What the schedule backs up')} />
          {changing ? <>
            <Field label={t('Password for scheduled backups')} error={f.problems.password} hint={t('Optional. It seals them, and keeps keys and other secrets in them.')}>
              <Input type="password" autoComplete="new-password" maxLength={LIMITS.BackupScheduleChange.password.maxLength} value={password} onChange={(e) => setPassword(e.target.value)} />
            </Field>
            {password && <Field label={t('The same password again')} error={f.problems.again}>
              <Input type="password" autoComplete="new-password" maxLength={LIMITS.BackupScheduleChange.password.maxLength} value={again} onChange={(e) => setAgain(e.target.value)} />
            </Field>}
          </> : (
            <Row label={t('Password for scheduled backups')} desc={t('They’re sealed with one. It’s never shown.')}>
              <Button size="sm" onClick={() => setChanging(true)}>{t('Change the password')}</Button>
              <Button size="sm" onClick={() => void clear()}>{t('Take it away')}</Button>
            </Row>
          )}
        </>}
        {f.failure && <div className="error" role="alert">{f.failure}</div>}
        <div className="app-actions"><Button type="submit" variant="primary" busy={f.busy} disabled={(sameSchedule(now, kept) && !password) || (on && !draft.parts.length)}>{t('Save schedule')}</Button></div>
      </form>
      {view.lastError && <Notice tone="danger" title={t('The last scheduled backup failed')}>{view.lastError}</Notice>}
      {view.lastAuto && <p className="muted app-pad">{t('Last scheduled backup: {time}', { time: whenText(view.lastAuto) })}</p>}
    </Section>
  )
}
