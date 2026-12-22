// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState } from 'react'
import { t } from '../../../i18n'
import { IconFile, IconFolder, IconRefresh } from '../../../icons'
import { fileSizeText } from '../../../sizeText'
import { Button } from '../../../ui/Button'
import { EmptyState } from '../../../ui/EmptyState'
import { Field, Input } from '../../../ui/Field'
import { ask } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import { changeLogSettings, downloadLogFilePath, LIMITS, openLogFolder } from '../../api/client.generated'
import { BASE } from '../../api/http'
import { FolderPicker } from '../../FolderPicker'
import { useFormState } from '../../forms'
import { saveFile } from '../../screens/files'
import { useSession } from '../../session'
import { Section } from '../../ui/parts'
import { why } from '../../words'
import type { Page } from './Logs'
import { keepsLess } from './model'
import { moment } from './words'

// Where the log files are, and the files themselves.
export function Files({ view, reload, change, busy: saving }: Page) {
  const { http } = useSession()
  const [dir, setDir] = useState(view.dir)
  const [picking, setPicking] = useState(false)
  const { form, problems, failure, busy, check, send } = useFormState<'dir'>()
  useEffect(() => { setDir(view.dir) }, [view.dir])
  const use = (path: string) => void send(['dir'], async () => {
    await changeLogSettings(http, { dir: path })
    reload()
    toast(t('Log folder saved'))
  })
  const open = async () => { try { await openLogFolder(http) } catch (e) { toast(why(e), { tone: 'danger' }) } }
  const used = view.files.reduce((n, f) => n + f.size, 0)
  return (
    <>
      <Section title={t('Where the logs are')} desc={t('New lines go to the folder you choose. Files already written stay where they are.')}>
        <div className="lg-dir">
          <IconFolder />
          <code><bdi>{view.dir}</bdi></code>
          {view.canOpen && <Button size="sm" onClick={() => void open()}>{t('Open folder')}</Button>}
        </div>
        <form ref={form} noValidate onSubmit={(e) => { e.preventDefault(); if (!busy && check(dir.trim() ? {} : { dir: t('Type the full path of a folder.') })) use(dir.trim()) }}>
          <Field label={t('Log folder')} error={problems.dir} hint={t('A full path on the server’s computer.')}>
            <Input value={dir} spellCheck={false} autoCapitalize="off" autoComplete="off" onChange={(e) => setDir(e.target.value)} />
          </Field>
          {failure && <div className="error" role="alert">{failure}</div>}
          <div className="app-actions app-pad">
            <Button variant="ghost" onClick={() => use('')}>{t('Use the usual folder')}</Button>
            <Button onClick={() => setPicking(true)}>{t('Browse')}</Button>
            <Button type="submit" busy={busy} disabled={dir.trim() === view.dir}>{t('Use this folder')}</Button>
          </div>
        </form>
        {picking && <FolderPicker onClose={() => setPicking(false)} onPick={(path) => { setPicking(false); setDir(path) }} />}
      </Section>
      {view.maxSize !== undefined && view.keepDays !== undefined && <Kept key={`${view.maxSize} ${view.keepDays}`} now={{ maxSize: view.maxSize, keepDays: view.keepDays }} change={change} busy={saving} />}
      <Section title={t('Log files')} desc={view.files.length > 0 ? t('{size} in all.', { size: fileSizeText(used) }) : undefined}
        actions={<Button size="sm" variant="ghost" icon={<IconRefresh />} onClick={reload}>{t('Refresh')}</Button>}>
        {view.files.length === 0 ? <EmptyState icon={<IconFile />} title={t('No log files yet')} text={t('The first one appears when the server has something to write.')} /> : (
          <ul className="lg-files">
            {view.files.map((f) => (
              <li key={f.name}>
                <div className="lg-file-text"><b>{f.name}</b><span>{fileSizeText(f.size)} · {moment(f.modified)}</span></div>
                <Button size="sm" aria-label={t('Download {name}', { name: f.name })} onClick={() => saveFile(BASE + downloadLogFilePath(f.name))}>{t('Download')}</Button>
              </li>
            ))}
          </ul>
        )}
      </Section>
    </>
  )
}

const MB = 1024 * 1024

// How much is kept. Keeping less deletes at once, so that is asked first.
function Kept({ now, change, busy }: { now: { maxSize: number; keepDays: number }; change: Page['change']; busy: boolean }) {
  const least = Math.ceil(LIMITS.LogSettingsChange.maxSize.minimum / MB), most = Math.floor(LIMITS.LogSettingsChange.maxSize.maximum / MB)
  const [size, setSize] = useState(String(Math.round(now.maxSize / MB)))
  const [days, setDays] = useState(String(now.keepDays))
  const [problems, setProblems] = useState<{ size?: string; days?: string }>({})
  const within = (text: string, min: number, max: number) => { const n = Number(text); return text.trim() && Number.isInteger(n) && n >= min && n <= max ? n : undefined }
  const same = size === String(Math.round(now.maxSize / MB)) && days === String(now.keepDays)
  const save = async () => {
    if (busy || same) return
    const s = within(size, least, most), d = within(days, LIMITS.LogSettingsChange.keepDays.minimum, LIMITS.LogSettingsChange.keepDays.maximum)
    setProblems({
      ...(s === undefined ? { size: t('Type a whole number from {min} to {max}.', { min: least, max: most }) } : {}),
      ...(d === undefined ? { days: t('Type a whole number from {min} to {max}.', { min: LIMITS.LogSettingsChange.keepDays.minimum, max: LIMITS.LogSettingsChange.keepDays.maximum }) } : {}),
    })
    if (s === undefined || d === undefined) return
    // A size left as it is shown stays as it is kept, rounded or not.
    const next = { maxSize: size === String(Math.round(now.maxSize / MB)) ? now.maxSize : s * MB, keepDays: d }
    if (keepsLess(now, next) && !await ask({ title: t('Delete log files now?'), body: t('Keeping less deletes what is beyond it at once, oldest first. This can’t be undone.'), confirm: t('Keep less'), danger: true })) return
    await change(next, t('Saved'))
  }
  return (
    <Section title={t('How much is kept')} desc={t('The oldest files are deleted by themselves.')}>
      <form className="ui-dialog-form app-pad" noValidate onSubmit={(e) => { e.preventDefault(); void save() }}>
        <Field label={t('Most space, in MB')} error={problems.size}>
          <Input inputMode="numeric" value={size} onChange={(e) => setSize(e.target.value)} />
        </Field>
        <Field label={t('Days kept, today included')} error={problems.days}>
          <Input inputMode="numeric" value={days} onChange={(e) => setDays(e.target.value)} />
        </Field>
        <div><Button type="submit" busy={busy} disabled={same}>{t('Save')}</Button></div>
      </form>
    </Section>
  )
}
