// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useRef, useState, type FormEvent } from 'react'
import { t, tn } from '../i18n'
import { IconClose, IconFolder } from '../icons'
import { Button, IconButton } from '../ui/Button'
import { Field, Input, Textarea } from '../ui/Field'
import { NO_FOLDER } from './AddLibrary'
import { LIMITS, type Library, type LibraryInput } from './api/client.generated'
import { FolderPicker } from './FolderPicker'
import { focusInvalid, wrongField } from './forms'
import { kindName } from './roles'
import { why } from './words'

// Changing a library's name and folders, and how one is listed. A new one is added with AddLibrary.

type Problems = { name?: string; folders?: string }

// One folder to a line, as the person typed them: blank lines and repeats are not folders.
export const foldersOf = (text: string): string[] => [...new Set(text.split(/\r?\n/).map((line) => line.trim()).filter(Boolean))]

// A full path starts at the root of a drive or of the computer: C:\, \\computer\share or /. Where it goes after that is the
// server's to say.
const isFullPath = (path: string) => /^([A-Za-z]:[\\/]|\\\\|\/)/.test(path)

export function LibraryForm({ library, onSave, onCancel }: { library: Library; onSave: (input: LibraryInput) => Promise<void>; onCancel?: () => void }) {
  const [name, setName] = useState(library.name)
  const [folders, setFolders] = useState((library.folders ?? []).join('\n'))
  const [problems, setProblems] = useState<Problems>({})
  const [failure, setFailure] = useState('')
  const [busy, setBusy] = useState(false)
  const [browsing, setBrowsing] = useState(false)
  const form = useRef<HTMLFormElement>(null)
  const chosenFolders = foldersOf(folders)
  const optional = NO_FOLDER.includes(library.kind)

  const take = (path: string) => {
    setFolders((was) => foldersOf(was + '\n' + path).join('\n'))
    setProblems((p) => ({ ...p, folders: undefined }))
    setBrowsing(false)
  }

  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (busy) return
    setFailure('')
    const list = foldersOf(folders)
    const found: Problems = {}
    if (!name.trim()) found.name = t('Type a name for this library.')
    if (!list.length && !optional) found.folders = t('Choose at least one folder.')
    else if (list.length > LIMITS.LibraryInput.folders.maxItems) found.folders = tn('A library can have up to {count} folder.', 'A library can have up to {count} folders.', LIMITS.LibraryInput.folders.maxItems)
    else if (!list.every(isFullPath)) found.folders = t('Each folder needs its full path, starting from the top of a drive or of the computer.')
    setProblems(found)
    if (found.name || found.folders) { focusInvalid(form.current); return }
    setBusy(true)
    try {
      await onSave({ name: name.trim(), kind: library.kind, folders: list })
    } catch (e) {
      const field = wrongField(e)
      if (field === 'name' || field === 'folders') setProblems({ [field]: why(e) }); else setFailure(why(e))
      focusInvalid(form.current)
    } finally {
      setBusy(false)
    }
  }

  return (<>
    <form ref={form} className="ui-dialog-form" noValidate onSubmit={(e) => void submit(e)}>
      <Field label={t('Name')} required error={problems.name} hint={t('{kind}. A library’s kind can’t be changed.', { kind: kindName(library.kind) })}>
        <Input value={name} onChange={(e) => setName(e.target.value)} maxLength={LIMITS.LibraryInput.name.maxLength} autoComplete="off" />
      </Field>
      <div className="app-folders" role="group" aria-label={t('Folders')}>
        <span className="ui-field-label">{t('Folders')}{optional && <span className="muted"> {t('(optional)')}</span>}</span>
        {chosenFolders.length > 0 && (
          <ul>{chosenFolders.map((f) => (
            <li key={f}><bdi>{f}</bdi><IconButton size="sm" label={t('Take {name} out', { name: f })} onClick={() => setFolders(chosenFolders.filter((x) => x !== f).join('\n'))}><IconClose /></IconButton></li>
          ))}</ul>
        )}
        <Button icon={<IconFolder />} onClick={() => setBrowsing(true)}>{chosenFolders.length ? t('Choose another folder') : t('Choose a folder')}</Button>
        <details>
          <summary>{t('Type a path instead')}</summary>
          <Field label={t('Folder paths')} hint={t('The full path of each folder on the server’s computer, one on each line.')}>
            <Textarea value={folders} onChange={(e) => setFolders(e.target.value)} rows={3} spellCheck={false} autoCapitalize="off" autoComplete="off" />
          </Field>
        </details>
        {problems.folders && <p className="error" role="alert">{problems.folders}</p>}
      </div>
      {failure && <div className="error" role="alert">{failure}</div>}
      <div className="actions app-actions">
        {onCancel && <Button variant="ghost" onClick={onCancel}>{t('Cancel')}</Button>}
        <Button type="submit" variant="primary" busy={busy}>{t('Save')}</Button>
      </div>
    </form>
    {browsing && <FolderPicker onClose={() => setBrowsing(false)} onPick={take} />}
  </>)
}

/** The folders of a library. */
export function Folders({ library }: { library: Library }) {
  if (!library.folders?.length) return null
  return <ul className="app-paths">{library.folders.map((f) => <li key={f}><bdi>{f}</bdi></li>)}</ul>
}
