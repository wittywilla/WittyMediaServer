// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState } from 'react'
import { t, tn } from '../../../i18n'
import { IconDownload, IconFile, IconFolder, IconRefresh } from '../../../icons'
import { Button, btnClass } from '../../../ui/Button'
import { EmptyState } from '../../../ui/EmptyState'
import { Input } from '../../../ui/Field'
import { Dialog } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import { changeLogSettings, downloadLogFilePath, listFolder, openLogFolder, type FolderListing, type LogSettings } from '../../api/client.generated'
import { useSession } from '../../session'
import { Section, Spinner } from '../../ui/parts'
import { fileSize, why } from '../../words'
import { age, href, when } from './shared'

// The server's folders, to choose one from any device.
function FolderDialog({ start, onPick, onClose }: { start: string; onPick: (path: string) => void; onClose: () => void }) {
  const { http } = useSession()
  const [path, setPath] = useState(start)
  const [listing, setListing] = useState<FolderListing | null>(null)
  const [problem, setProblem] = useState('')
  useEffect(() => {
    let gone = false
    setProblem('')
    listFolder(http, path ? { path } : {}).then((r) => { if (!gone) setListing(r) }).catch((e) => { if (!gone) { setProblem(why(e)); if (!listing) setPath('') } })
    return () => { gone = true }
  }, [http, path])
  const folders = listing?.entries.filter((e) => e.dir) ?? []
  return (
    <Dialog title={t('Choose folder…')} onClose={onClose} actions={<>
      <Button variant="ghost" onClick={onClose}>{t('Cancel')}</Button>
      <Button variant="primary" disabled={!listing?.path} onClick={() => listing && onPick(listing.path)}>{t('Use this folder')}</Button>
    </>}>
      {problem && <div className="error" role="alert">{problem}</div>}
      {!listing ? <Spinner /> : (
        <>
          <p role="status"><code>{listing.path || t('Choose where to start')}</code></p>
          <ul className="lg-files lg-pick">
            {listing.path && <li><Button variant="ghost" onClick={() => setPath(listing.parent ?? '')}>{listing.parent ? t('Up one folder') : t('All places')}</Button></li>}
            {(listing.path ? folders : listing.places).map((f) => (
              <li key={f.path}><Button variant="ghost" icon={<IconFolder />} onClick={() => setPath(f.path)}>{f.name}</Button></li>
            ))}
          </ul>
          {listing.more && <p className="muted">{t('Only the first folders are listed.')}</p>}
        </>
      )}
    </Dialog>
  )
}

// Where the logs are, how long they're kept, and the files themselves.
export function Files({ view, onView, reload }: { view: LogSettings; onView: (v: LogSettings) => void; reload: () => void }) {
  const { http } = useSession()
  const [dirInput, setDirInput] = useState(view.dir)
  const [picking, setPicking] = useState(false)
  const [problem, setProblem] = useState('')
  useEffect(() => { setDirInput(view.dir) }, [view.dir])
  const setDir = async (dir: string) => {
    setProblem('')
    try { onView(await changeLogSettings(http, { dir })); toast(t('Log folder saved')) } catch (e) { setProblem(why(e)) }
  }
  const open = async () => { try { await openLogFolder(http) } catch (e) { toast(why(e), { tone: 'danger' }) } }
  const used = view.files.reduce((n, f) => n + f.size, 0)
  return (
    <>
      <Section title={t('Where the logs are')} desc={t('New lines go to the folder you choose. Files already written stay where they are.')}>
        <div className="app-pad">
          <div className="lg-dir">
            <IconFolder />
            <code>{view.dir}</code>
            {view.canOpen && <Button size="sm" onClick={() => void open()}>{t('Open folder')}</Button>}
          </div>
          <form className="lg-dir-edit" onSubmit={(e) => { e.preventDefault(); if (dirInput.trim() && dirInput !== view.dir) void setDir(dirInput) }}>
            <Button onClick={() => setPicking(true)}>{t('Choose folder…')}</Button>
            <Input aria-label={t('Log folder')} aria-invalid={!!problem || undefined} aria-describedby={problem ? 'lg-dir-problem' : undefined} spellCheck={false} maxLength={4096} value={dirInput} onChange={(e) => setDirInput(e.target.value)} />
            <Button type="submit" disabled={!dirInput.trim() || dirInput === view.dir}>{t('Use this folder')}</Button>
            <Button variant="ghost" onClick={() => void setDir('')}>{t('Default')}</Button>
          </form>
          {problem && <div className="error lg-note" role="alert" id="lg-dir-problem">{problem}</div>}
          <p className="lg-limits">
            {t('Using {used} of {max}.', { used: fileSize(used), max: fileSize(view.health.maxSize) })}{' '}
            {tn('Files older than {count} day are deleted, and the oldest go first when the limit is reached.', 'Files older than {count} days are deleted, and the oldest go first when the limit is reached.', view.health.keepDays)}
          </p>
        </div>
      </Section>
      <Section title={t('Log files')} actions={<Button size="sm" variant="ghost" icon={<IconRefresh />} onClick={reload}>{t('Refresh')}</Button>}>
        <div className="app-pad">
          {view.files.length === 0
            ? <EmptyState icon={<IconFile />} title={t('No log files yet')} text={t('The first one appears when the server has something to write.')} />
            : (
              <ul className="lg-files">
                {view.files.map((f) => (
                  <li key={f.name}>
                    <div className="lg-file-text">
                      <b>{f.name}</b>
                      <span title={when(f.modified)}>{fileSize(f.size)} · {age(f.modified)}</span>
                    </div>
                    <a className={btnClass()} href={href(downloadLogFilePath(f.name))} download={f.name} aria-label={t('Download {name}', { name: f.name })}><IconDownload />{t('Download')}</a>
                  </li>
                ))}
              </ul>
            )}
        </div>
      </Section>
      {picking && <FolderDialog start={view.dir} onClose={() => setPicking(false)} onPick={(p) => { setPicking(false); void setDir(p) }} />}
    </>
  )
}
